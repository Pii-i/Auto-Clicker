//! Short synthesized effects. Only the audio thread owns the PCM data and WinMM handles.
use serde::{Deserialize, Serialize};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
use windows::{Win32::Media::Audio::*, core::PSTR};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pack {
    Bubble,
    Wood,
    Pixel,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub enabled: bool,
    pub ui: bool,
    pub clicks: bool,
    pub volume: [u8; 2],
    pub pack: Pack,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: true,
            ui: true,
            clicks: false,
            volume: [30; 2],
            pack: Pack::Bubble,
        }
    }
}
#[derive(Default)]
struct Gate(Option<Instant>);
impl Gate {
    fn admit(&mut self, now: Instant, ms: u64) -> bool {
        if self
            .0
            .is_some_and(|t| now.duration_since(t) < Duration::from_millis(ms))
        {
            return false;
        }
        self.0 = Some(now);
        true
    }
}
struct Cue {
    pack: Pack,
    clicks: bool,
    volume: u8,
    at: Instant,
}
pub struct Player {
    queue: mpsc::SyncSender<Cue>,
    gates: [Gate; 2],
}
impl Player {
    pub fn new() -> Self {
        let (queue, rx) = mpsc::sync_channel(4);
        let _ = std::thread::Builder::new()
            .name("pulse-sfx".into())
            .spawn(move || playback(rx));
        Self {
            queue,
            gates: Default::default(),
        }
    }
    pub fn play(&mut self, s: &Settings, clicks: bool) {
        let i = clicks as usize;
        let at = Instant::now();
        if s.enabled
            && [s.ui, s.clicks][i]
            && s.volume[i] > 0
            && self.gates[i].admit(at, if clicks { 100 } else { 140 })
        {
            let _ = self.queue.try_send(Cue {
                pack: s.pack,
                clicks,
                volume: s.volume[i].min(100),
                at,
            });
        }
    }
}
const RATE: u32 = 44100;
fn sample(pack: Pack, clicks: bool) -> Vec<i16> {
    let len = if clicks { 0.052 } else { 0.115 };
    (0..(RATE as f32 * len) as usize)
        .map(|i| {
            let t = i as f32 / RATE as f32;
            let x = t / len;
            let a = std::f32::consts::TAU * t * if clicks { 1.28 } else { 1. };
            let wave = match pack {
                Pack::Bubble => (a * (465. + 430. * x)).sin(),
                Pack::Wood => ((a * 735.).sin() + 0.42 * (a * 1631.).sin()) * (-3. * x).exp(),
                Pack::Pixel => {
                    if (a * 880.).sin() > 0. {
                        0.55
                    } else {
                        -0.55
                    }
                }
            };
            (wave * (t * 600.).min(1.) * (1. - x).powi(2) * 14500.) as i16
        })
        .collect()
}
const HEADER: u32 = size_of::<WAVEHDR>() as u32;
struct Voice {
    device: HWAVEOUT,
    header: Box<WAVEHDR>,
    pcm: Vec<i16>,
    prepared: bool,
}
impl Voice {
    fn open() -> Option<Self> {
        let fmt = WAVEFORMATEX {
            wFormatTag: 1,
            nChannels: 1,
            nSamplesPerSec: RATE,
            nAvgBytesPerSec: RATE * 2,
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let mut device = HWAVEOUT::default();
        // No callbacks. Header and buffer remain allocated until unprepare succeeds.
        if unsafe {
            waveOutOpen(
                Some(&mut device),
                WAVE_MAPPER,
                &fmt,
                None,
                None,
                CALLBACK_NULL,
            )
        } != 0
        {
            return None;
        }
        Some(Self {
            device,
            header: Default::default(),
            pcm: Vec::with_capacity(RATE as usize / 8),
            prepared: false,
        })
    }
    fn submit(&mut self, data: &[i16], volume: u8) -> bool {
        unsafe {
            if self.prepared
                && waveOutUnprepareHeader(self.device, &raw mut *self.header, HEADER) != 0
            {
                return false;
            }
            self.pcm.clear();
            self.pcm.extend(
                data.iter()
                    .map(|&v| (i32::from(v) * i32::from(volume) / 100) as i16),
            );
            *self.header = WAVEHDR {
                lpData: PSTR(self.pcm.as_mut_ptr().cast()),
                dwBufferLength: std::mem::size_of_val(data) as u32,
                ..Default::default()
            };
            self.prepared = waveOutPrepareHeader(self.device, &raw mut *self.header, HEADER) == 0;
            self.prepared && waveOutWrite(self.device, &raw mut *self.header, HEADER) == 0
        }
    }
}
impl Drop for Voice {
    fn drop(&mut self) {
        unsafe {
            waveOutReset(self.device);
            if self.prepared
                && waveOutUnprepareHeader(self.device, &raw mut *self.header, HEADER) != 0
            {
                // A faulty driver may still own both allocations.
                std::mem::forget(std::mem::take(&mut self.header));
                std::mem::forget(std::mem::take(&mut self.pcm));
            }
            waveOutClose(self.device);
        }
    }
}
fn playback(rx: mpsc::Receiver<Cue>) {
    let bank = [Pack::Bubble, Pack::Wood, Pack::Pixel].map(|p| [sample(p, false), sample(p, true)]);
    let mut voices: Vec<_> = (0..4).filter_map(|_| Voice::open()).collect();
    let mut gate = Gate::default();
    for cue in rx {
        if cue.at.elapsed() > Duration::from_millis(90)
            || (cue.clicks && !gate.admit(Instant::now(), 100))
        {
            continue;
        }
        let data = &bank[cue.pack as usize][cue.clicks as usize];
        voices.iter_mut().any(|v| v.submit(data, cue.volume));
    }
}
#[test]
fn bounded_feedback() {
    let mut gate = Gate::default();
    let now = Instant::now();
    assert_eq!(
        (0..1000)
            .filter(|ms| gate.admit(now + Duration::from_millis(*ms), 100))
            .count(),
        10
    );
    for p in [Pack::Bubble, Pack::Wood, Pack::Pixel] {
        for clicks in [false, true] {
            let pcm = sample(p, clicks);
            assert!(pcm.iter().any(|v| *v != 0));
            assert_eq!(pcm.last(), Some(&0));
        }
    }
}

#[test]
#[ignore = "需要 Windows 音频输出设备，使用零音量缓冲区"]
fn silent_device_roundtrip() {
    let mut voices: Vec<_> = (0..4).filter_map(|_| Voice::open()).collect();
    assert_eq!(voices.len(), 4, "需要四个 WinMM 声道");
    let pcm = sample(Pack::Bubble, false);
    for voice in &mut voices {
        assert!(voice.submit(&pcm, 0));
    }
    std::thread::sleep(Duration::from_millis(400));
    for voice in &mut voices {
        assert!(voice.submit(&pcm, 0));
    }
}
