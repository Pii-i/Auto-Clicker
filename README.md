# Pulse

Windows 键鼠自动化工具，当前为第一阶段核心库和离线配置检查器。未接入 GUI、全局热键、任务执行或系统输入。

## 在项目目录中运行

使用 Rust Stable 和 Windows x64 MSVC 构建环境。首次构建需要下载锁文件中的依赖。

~~~powershell
cargo run --locked
cargo run --locked -- check .\examples\basic.json
~~~

无参数时校验内置示例。指定 check 时只读检查本地 JSON，成功返回 0，错误返回 1。语法错误显示行列，业务校验失败显示字段或动作路径。数组下标从 0 开始。

[示例配置](examples/basic.json) 描述一个默认禁用的任务，目标进程为 notepad.exe，计划延迟 200 ms 后按 100 ms 周期点击左键三次。当前命令仅验证配置，不启动目标程序，不注册热键，不发出点击。

## 当前约束

- 文件采用 UTF-8 JSON，版本为 1，最大 4 MiB。键盘使用数字虚拟键码，鼠标使用 left、right、middle、side1、side2。
- 每个任务及其嵌套动作共用动作 ID 空间。任务引用限同一配置。每个动作组内部的按下和释放必须配对，暂不允许跨循环或任务调用持键。
- 热键冲突按配置检查，禁用任务也参与检查。保守禁止输出快捷键主键。实际系统注册是否可用需后续在 Windows 验证。
- 周期至少 10 ms。这里只校验计划参数，运行限速、停止时延和实际频率尚未实现或测量。

## 开发检查

~~~powershell
cargo fmt --check
cargo check --locked
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
~~~

参见 [需求](docs/REQUIREMENTS.md)、[架构](docs/ARCHITECTURE.md) 和 [路线图](docs/ROADMAP.md)。
