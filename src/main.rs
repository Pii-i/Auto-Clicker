//! 离线配置检查入口。仅解析文件，不启动任务。
#![forbid(unsafe_code)]
use pulse::domain::{ConfigFile, MAX_BYTES};
use std::{fs::File, io::Read, process::ExitCode};

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let data = match (args.next(), args.next(), args.next()) {
        (None, None, None) => include_bytes!("../examples/basic.json").to_vec(),
        (Some(flag), Some(path), None) if flag == "check" => {
            let mut bytes = Vec::new();
            File::open(path)?
                .take(MAX_BYTES as u64 + 1)
                .read_to_end(&mut bytes)?;
            bytes
        }
        _ => return Err("用法：pulse check <配置.json>".into()),
    };
    let cfg = ConfigFile::parse(&data)?;
    println!(
        "Pulse | 配置校验通过，共 {} 个配置、{} 个任务。未发送输入。",
        cfg.profiles.len(),
        cfg.profiles.iter().map(|p| p.tasks.len()).sum::<usize>()
    );
    Ok(())
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("校验失败：{e}");
            ExitCode::FAILURE
        }
    }
}
