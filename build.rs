//! 从同一个图标源生成窗口、托盘和资源管理器图标。
mod icon;
use std::{env, fs, path::PathBuf};

fn bitmap(size: usize, rgba: &[u8]) -> Vec<u8> {
    // BITMAPINFOHEADER 后依次是自底向上的 BGRA 和按 32 位对齐的透明掩码。
    let stride = size.div_ceil(32) * 4;
    let mut data = vec![0; 40 + rgba.len() + stride * size];
    data[..4].copy_from_slice(&40u32.to_le_bytes());
    data[4..8].copy_from_slice(&(size as u32).to_le_bytes());
    data[8..12].copy_from_slice(&(size as u32 * 2).to_le_bytes());
    data[12..16].copy_from_slice(&[1, 0, 32, 0]);
    for (y, row) in rgba.chunks_exact(size * 4).rev().enumerate() {
        for (x, &[r, g, b, a]) in row.as_chunks::<4>().0.iter().enumerate() {
            let start = 40 + (y * size + x) * 4;
            data[start..start + 4].copy_from_slice(&[b, g, r, a]);
            if a == 0 {
                data[40 + rgba.len() + stride * y + x / 8] |= 0x80 >> (x % 8);
            }
        }
    }
    data
}

fn resource(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    // 固定 32 字节的资源头，类型和名称均使用数字 ID，语言中立。
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(32u32.to_le_bytes());
    for n in [0xffff, kind, 0xffff, id] {
        out.extend(n.to_le_bytes());
    }
    out.extend([0; 16]);
    out.extend(data);
    out.resize(out.len().next_multiple_of(4), 0);
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=icon.rs");
    let dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    const SIZES: [usize; 10] = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256];
    let mut ico = vec![0, 0, 1, 0, SIZES.len() as u8, 0];
    let mut images = Vec::new();
    let mut res = Vec::new();
    resource(&mut res, 0, 0, &[]);
    let mut group = ico.clone();
    for (i, size) in SIZES.into_iter().enumerate() {
        let rgba = icon::draw(size);
        if size == 32 {
            fs::write(dir.join("pulse.rgba"), &rgba).unwrap();
        }
        let data = bitmap(size, &rgba);
        if size <= 32 {
            fs::write(dir.join(format!("tray-{size}.dib")), &data).unwrap();
        }
        let id = i as u16 + 1;
        resource(&mut res, 3, id, &data); // RT_ICON
        // ICO 和 EXE 图标组共享前 12 字节。ICO 最后写偏移，图标组写资源 ID。
        let entry_start = group.len();
        // 宽高字段为 0 时代表 256 像素。
        group.extend([size as u8, size as u8, 0, 0, 1, 0, 32, 0]);
        group.extend((data.len() as u32).to_le_bytes());
        let offset = 6 + 16 * SIZES.len() + images.len();
        ico.extend_from_slice(&group[entry_start..]);
        ico.extend((offset as u32).to_le_bytes());
        images.extend_from_slice(&data);
        group.extend(id.to_le_bytes());
    }
    ico.extend(images);
    fs::write(dir.join("pulse.ico"), ico).unwrap();
    resource(&mut res, 14, 1, &group); // RT_GROUP_ICON
    let path = dir.join("pulse.res");
    fs::write(&path, res).unwrap();
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bin=pulse={}", path.display());
    }
}
