mod editor;
mod platform;
mod sequence;
mod sound;
mod ui;
mod worker;
mod workspace;
use pulse::domain::{ConfigFile, MAX_BYTES};
use std::{
    fs::File,
    io::{self, BufRead, Read, Write},
    path::Path,
    process::ExitCode,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn summary(data: &[u8]) -> Result<String> {
    let cfg = ConfigFile::parse(data)?;
    Ok(format!(
        "Pulse | 配置校验通过，共 {} 个配置、{} 个任务。未发送输入。",
        cfg.profiles.len(),
        cfg.profiles.iter().map(|p| p.tasks.len()).sum::<usize>()
    ))
}

fn check_file(path: &Path) -> Result<String> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    summary(&bytes)
}

fn interactive(input: impl BufRead, mut out: impl Write) -> io::Result<()> {
    writeln!(
        out,
        "Pulse  {}  |  离线配置检查器",
        env!("CARGO_PKG_VERSION")
    )?;
    writeln!(out, "当前模式仅检查配置，无参数运行打开连点窗口。")?;
    write!(out, "\n内置示例  ")?;
    match summary(include_bytes!("../examples/basic.json")) {
        Ok(msg) => writeln!(out, "{msg}")?,
        Err(err) => writeln!(out, "校验失败：{err}")?,
    }
    let mut lines = input.lines();
    loop {
        write!(
            out,
            "\n拖入 JSON 文件或粘贴路径后按回车。直接按回车退出。\n> "
        )?;
        out.flush()?;
        let Some(line) = lines.next() else { break };
        let line = line?;
        let path = line.trim().trim_matches('"');
        if path.is_empty() {
            break;
        }
        match check_file(Path::new(path)) {
            Ok(msg) => writeln!(out, "{msg}")?,
            Err(err) => writeln!(out, "校验失败：{err}")?,
        }
    }
    Ok(())
}

fn run() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    match (args.next(), args.next(), args.next()) {
        (Some(flag), None, None) if flag == "interactive" => {
            interactive(io::stdin().lock(), io::stdout().lock())?;
        }
        (None, None, None) => {
            platform::detach_console();
            if let Err(e) = ui::open() {
                platform::alert(&format!("Pulse 启动失败：{e}"));
                return Err(e.into());
            }
        }
        (Some(flag), Some(path), None) if flag == "check" => {
            println!("{}", check_file(Path::new(&path))?)
        }
        _ => return Err("用法：pulse check <配置.json>".into()),
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interactive_retries_until_empty_line() {
        let mut output = Vec::new();
        let input = b"Cargo.toml\r\n\"examples/basic.json\"\r\n\r\nCargo.toml\r\n";
        interactive(&input[..], &mut output).unwrap();
        let text = String::from_utf8(output).unwrap();
        assert_eq!(text.matches("校验失败").count(), 1);
        assert_eq!(text.matches("校验通过").count(), 2);
        assert_eq!(text.matches("直接按回车退出").count(), 3);
    }
}
