use std::process::Command;
#[test]
fn validates_external_file() {
    let output = Command::new(env!("CARGO_BIN_EXE_pulse"))
        .args(["check", "examples/basic.json"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("未发送输入"));
}
#[test]
fn invalid_interval_returns_field_path() {
    let path = std::env::temp_dir().join(format!("pulse-{}-bad-interval.json", std::process::id()));
    let mut cfg =
        pulse::domain::ConfigFile::parse(include_bytes!("../examples/basic.json")).unwrap();
    cfg.profiles[0].tasks[0].schedule.interval_ms = 0;
    let mut file = std::fs::File::create_new(&path).unwrap();
    serde_json::to_writer(&mut file, &cfg).unwrap();
    drop(file);
    let output = Command::new(env!("CARGO_BIN_EXE_pulse"))
        .arg("check")
        .arg(&path)
        .output();
    std::fs::remove_file(path).unwrap();
    let output = output.unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("profiles[0].tasks[0].schedule.interval_ms")
    );
}
