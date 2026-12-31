# Pulse

Windows x64 单任务鼠标连点器。双击 target\debug\pulse.exe 打开桌面窗口。启动时不注册热键，也不发送输入。

1. 选择左键、右键或中键。点击数字可输入新值。默认每 100 ms 点击一次，共 10 次。初次使用建议在空白测试窗口定次 1 次。
2. 点击「启用热键」，切换至目标窗口，把鼠标放到安全的点击位置，按 F8。程序绑定此时的前台窗口，约 300 ms 后开始向当前光标位置发送真实点击。窗口内移动鼠标会改变点击位置。
3. F8 停止，Ctrl + Alt + F10 急停。Ctrl + Alt + F9 暂停或恢复。失焦、鼠标移出或按下鼠标键会暂停，回到目标后手动恢复。按住修饰键期间暂缓发送。完成或停止后须重新启用热键。

系统前台检查与实际输入之间仍有竞态。避免在敏感页面或破坏性操作附近使用。输入成对发送，计数表示系统接受的点击数，目标程序可能忽略模拟输入。当前热键固定，界面参数未持久化，JSON 检查器独立于运行界面。

## 在项目目录中运行

使用 Rust Stable 和 Windows x64 MSVC 构建环境。首次构建需要下载锁文件中的依赖。

~~~powershell
cargo run --locked
cargo run --locked -- check .\examples\basic.json
~~~

使用 cargo run --locked -- interactive 打开交互式配置检查器。拖入 JSON 文件或粘贴路径后按回车，可连续检查多个文件。直接按回车退出。

指定 check 时只读检查本地 JSON，成功返回 0，错误返回 1。语法错误显示行列，业务校验失败显示字段或动作路径。数组下标从 0 开始。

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
