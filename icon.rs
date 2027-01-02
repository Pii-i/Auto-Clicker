//! Pulse 的圆形按键、脉冲线和鼠标指针。所有尺寸直接在同一套 100×100 坐标上采样。
type Point = (f32, f32);
type Rgb = [u8; 3];

const INK: Rgb = [28, 52, 70];
const GOLD: Rgb = [250, 193, 83];
const CREAM: Rgb = [255, 250, 233];
const CORAL: Rgb = [240, 102, 77];

const PULSE: [Point; 7] = [
    (15., 45.),
    (27., 45.),
    (35., 24.),
    (46., 65.),
    (56., 35.),
    (62., 45.),
    (75., 45.),
];
const POINTER: [Point; 8] = [
    (59., 56.),
    (96., 70.),
    (81., 75.),
    (95., 89.),
    (87., 97.),
    (73., 83.),
    (68., 96.),
    (59., 56.),
];

fn stroke((x, y): Point, path: &[Point], radius: f32) -> bool {
    path.windows(2).any(|pair| {
        let (u, v) = (x - pair[0].0, y - pair[0].1);
        let (a, b) = (pair[1].0 - pair[0].0, pair[1].1 - pair[0].1);
        let t = ((u * a + v * b) / (a * a + b * b)).clamp(0., 1.);
        (u - t * a).powi(2) + (v - t * b).powi(2) <= radius * radius
    })
}

fn inside((x, y): Point, polygon: &[Point]) -> bool {
    let mut odd = false;
    for pair in polygon.windows(2) {
        let ((a, b), (c, d)) = (pair[0], pair[1]);
        if (b > y) != (d > y) && x < a + (y - b) * (c - a) / (d - b) {
            odd = !odd;
        }
    }
    odd
}

fn sample(p: Point, small: bool) -> Option<Rgb> {
    let (x, y) = p;
    let radius = |cy: f32| (x - 46.).powi(2) + (y - cy).powi(2);
    if x > 52. && y > 50. {
        if stroke(p, &POINTER, if small { 2.65 } else { 2.15 }) {
            return Some(INK);
        }
        if inside(p, &POINTER) {
            return Some(if !small && stroke(p, &[(63.8, 62.), (68., 78.)], 1.05) {
                [255, 163, 117]
            } else {
                CORAL
            });
        }
        if !small && radius(44.) < 40.5 * 40.5 && stroke(p, &POINTER, 4.25) {
            return Some(CREAM);
        }
    }
    if radius(46.) > 45. * 45. {
        return None;
    }
    let face = if small { 39. } else { 40.5 };
    if radius(44.) > face * face {
        return Some(INK);
    }
    if stroke(p, &PULSE, if small { 4.6 } else { 3.7 }) {
        return Some(INK);
    }
    if !small {
        if radius(39.) > 40.5 * 40.5 {
            return Some([234, 146, 57]);
        }
        let within_arc =
            x <= 30. && y <= 31. && (32.0_f32.powi(2)..=35.0_f32.powi(2)).contains(&radius(44.));
        if within_arc
            || [(15.12, 31.), (30., 14.57), (36., 12.)]
                .iter()
                .any(|&(u, v)| (x - u).powi(2) + (y - v).powi(2) <= 2.25)
        {
            return Some(CREAM);
        }
    }
    Some(GOLD)
}

pub fn draw(size: usize) -> Vec<u8> {
    // 直通 alpha，边缘只平均被覆盖的样本，避免浅色任务栏上的黑边。
    let samples = if size <= 48 { 8 } else { 4 };
    let scale = 100. / (size * samples) as f32;
    let mut rgba = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            let mut sums = [0usize; 3];
            let mut count = 0;
            for dy in 0..samples {
                for dx in 0..samples {
                    let p = (
                        ((x * samples + dx) as f32 + 0.5) * scale,
                        ((y * samples + dy) as f32 + 0.5) * scale,
                    );
                    if let Some(rgb) = sample(p, size <= 24) {
                        for (sum, value) in sums.iter_mut().zip(rgb) {
                            *sum += value as usize;
                        }
                        count += 1;
                    }
                }
            }
            rgba.extend(sums.map(|sum| (sum / count.max(1)) as u8));
            rgba.push(((count * 255 + samples * samples / 2) / (samples * samples)) as u8);
        }
    }
    rgba
}
