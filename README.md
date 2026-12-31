# Pulse

Windows x64 键鼠连点器。双击 target\debug\pulse.exe 打开窗口。启动时不注册热键、不恢复运行中的任务。

1. 左侧新建、选择任务，右侧编辑名称、鼠标键或键盘键、10 至 60000 ms 间隔、定次或无限模式。支持左中右键、字母、数字、空格、小键盘数字和 F1 至 F11。最多 16 个任务。
2. 在任务设置中选热键主键和 Ctrl、Alt、Shift 组合。任务启动键独立，暂停和急停全局共享。不能让输出键与任一热键主键相同。
3. 点击「启用全部热键」，切到目标窗口按对应任务热键（首个任务默认 F8），约 300 ms 后开始发送输入。首次测试建议在空白测试窗口只执行 1 次。再次按任务热键停止该任务。单任务完成后仍可用热键重启。
4. Ctrl + Alt + F9 默认全局暂停或恢复。切走窗口或鼠标任务光标越界会暂停。所有活动任务都因失焦暂停时，回到目标窗口按暂停键可恢复该目标。全局暂停期间失焦时，先解除全局暂停，再手动恢复失焦任务。
5. Ctrl + Alt + F10 默认急停。急停、全部停止或关闭程序会停止所有任务并释放热键。要修改参数，先全部停止。

工作区保存到 %LOCALAPPDATA%\Pulse\workspace.json，上一版保留为 workspace.bak。仅保存有效参数。原文件异常时尝试读取备份并停止写入。工作区和下述完整宏配置检查器各自使用独立的 JSON 格式。

按键在同一轮调度内独占，冲突或超出每秒 250 对事件预算时跳过并计数。窗口检查与实际发送之间有竞态，避免在敏感窗口使用。计数代表系统接受的输入对，目标程序可能忽略模拟输入。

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
- 周期至少 10 ms。实际频率和停止时延尚未实测。

## 开发检查

~~~powershell
cargo fmt --check
cargo check --locked
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
~~~

参见 [需求](docs/REQUIREMENTS.md)、[架构](docs/ARCHITECTURE.md) 和 [路线图](docs/ROADMAP.md)。

