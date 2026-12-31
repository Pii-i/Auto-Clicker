# Pulse 架构设计

第一阶段评审稿。产品约束见 [需求](REQUIREMENTS.md)。以下为建议实现，目录表示计划边界，随功能落地创建。

## 选型与取舍

本机 rustc 与 cargo 均为 1.101.0，stable-x86_64-pc-windows-msvc。以下版本经 cargo search 逐项查询 crates.io 核对。尚未解析完整依赖树、验证特性或编译，建项时按需引入并提交 Cargo.lock。

|选择|用途和取舍|
|---|---|
|eframe 0.38.1、egui 0.38.1|原生窗口与即时模式 GUI，优先用 eframe 重导出的 egui 保持版本统一。需要自行实现视觉规范、中文字体加载、拖排与空闲重绘控制。|
|windows 0.101.0|按需启用 Win32 接口，集中处理系统句柄、消息循环、错误和资源回收。|
|serde 1.0.230、serde_json 1.0.158、directories 6.0.0|类型化 JSON，使用当前用户本地应用目录。|
|crossbeam-channel 0.5.17|相对标准库单接收队列，更便于多通道等待和有界背压。必须独立处理急停。|
|tracing 0.1.45、tracing-subscriber 0.3.24|结构化事件和过滤，限制日志容量。|
|thiserror 2.0.28、anyhow 1.0.105|领域错误可分支处理，应用启动和诊断保留上下文。|

建议单 Cargo 包，lib 承载可测模块，bin 负责装配。相较多 crate 工作区，初期维护成本低，代价是依赖方向需通过评审核查。建议用单调时钟驱动一个调度线程，避免每个任务一个线程带来的竞态和资源增长。代价是动作必须拆成短步骤，禁止在执行线程做文件操作、等待用户或整段休眠。

## 计划目录

~~~text
Pulse/
  Cargo.toml  Cargo.lock  README.md  .gitignore  提示词.md
  docs/
    REQUIREMENTS.md  ARCHITECTURE.md  ROADMAP.md  TESTING.md  USER_GUIDE.md
  assets/
    pulse.ico  locales/zh-CN.json
  src/
    main.rs  lib.rs  error.rs  telemetry.rs
    app/
      mod.rs  controller.rs  command.rs  snapshot.rs  shutdown.rs
    domain/
      mod.rs  profile.rs  task.rs  action.rs  key.rs  validation.rs
    scheduler/
      mod.rs  clock.rs  queue.rs  lifecycle.rs  limits.rs
    executor/
      mod.rs  plan.rs  cursor.rs  step.rs
    input/
      mod.rs  backend.rs  ownership.rs
    hotkeys/
      mod.rs  bindings.rs  trigger.rs
    platform/
      mod.rs  windows/
        mod.rs  send_input.rs  message_loop.rs  hooks.rs  foreground.rs
        dpi.rs  tray.rs  startup.rs  metrics.rs  storage.rs
    config/
      mod.rs  store.rs  migration.rs  import.rs
    recorder/
      mod.rs  session.rs  simplify.rs
    ui/
      mod.rs  shell.rs  theme.rs  widgets.rs  i18n.rs
      tasks.rs  editor.rs  profiles.rs  logs.rs  settings.rs
  tests/
    support/mod.rs  scheduling.rs  hotkeys.rs  cleanup.rs  focus.rs
    persistence.rs  macros.rs  recording.rs  endurance.rs
  packaging/
    build.ps1  app.manifest
~~~

## 执行路径

1. UI 提交编辑草稿。控制层验证配置和引用图，生成不可变执行计划。运行沿用启动时版本，普通编辑下次启动生效；修改目标、删除或切换配置先停止旧任务并确认释放。
2. Windows 消息线程接收热键、前台和电源变化。回调仅筛选与投递。控制层将普通命令投到有界队列，满时拒绝新启动并提示。急停直接设置原子停止标志、递增运行代号并唤醒调度器。每个输入步骤检查代号，丢弃旧启动和到期事件。松键取消及失焦也不能因队列满而丢失，溢出时触发保护停机。
3. 调度器独占运行表、截止时间最小堆和键位表。Clock 提供单调时间，测试用手动时钟直接推进调度核心；外层按最近截止时间阻塞等待命令。到期先处理停止和释放，再按到期时间、优先级、入队序号执行。限制单批步数，每步复查取消和目标。
4. 执行器用动作游标、循环栈和调用栈推进，返回输入请求、下次唤醒时间、结束或失败。点击拆成按下、定时等待、释放。调用只内联目标动作，沿用调用方窗口和预算，不启动被调任务的调度器。停止动作结束整个调用链。
5. InputBackend 报告实际发送数量与错误。Mock 记录虚拟时间和事件，可模拟部分成功。生产端逐项登记成功按下的键，逆序释放。失败停止任务并报告未释放项，阻止受影响键再次使用。日志与保存由后台处理，UI 只读最新快照，统计更新限频，错误和状态变化主动唤醒界面。

## 数据契约

|类型|主要字段及约束|
|---|---|
|ConfigFile|schema_version、settings、profiles、active_profile_id。运行状态、句柄、物理键状态不落盘。|
|Profile|稳定 ID、名称、目标规则、失焦与恢复策略、任务列表。任务可继承或收紧目标限制。|
|Task|稳定 ID、名称、组、启用状态、快捷键、触发方式、调度参数、动作数组。名称可改，引用只用 ID。|
|Schedule|启动延迟、周期、固定频率或固定延迟、无限或次数或时长、优先级、每轮超时、冲突等待上限、重叠策略和队列容量。|
|Action|带类型标签和动作 ID。Down、Up、Tap、Hold、DoubleClick、Move、Scroll、Chord、Wait、Loop、Call、Stop。Key 区分键盘及鼠标键，坐标区分虚拟桌面绝对像素和相对位移。|
|RunState|运行代号、状态、暂停原因集合、执行游标、到期时间、活动耗时、成功和跳过次数、预留资源、已发送按下集合、最近错误。|

持久化时间使用整数毫秒，界面按 1000 / CPS 换算并显示舍入后值。校验零值、溢出、无效组合、重复 ID、不可达释放和跨配置调用。建议导入上限 4 MiB、每配置 256 个任务、总计 10,000 个动作节点、循环与调用合计深度 8、每轮最多 100,000 步、排队上限 16。先限长再解析，检查引用图环路与展开成本，运行期重复检查。复制配置时重映射内部引用，复制任务默认清空快捷键。

配置按版本逐级迁移，保留源文件，未知未来版本只读拒载。首次格式 v1，迁移用明确标注的测试旧格式验证。单写者合并变更，同目录临时文件写入、刷盘、原子替换并保留上次有效备份。损坏时隔离并提示从校验通过的备份恢复，禁止静默覆盖。

## 状态与调度

|当前状态|事件|下一状态及行为|
|---|---|---|
|Idle / Completed / Failed|启动且校验通过|Scheduled，重建运行上下文，未清理错误须先解除|
|Scheduled|到期且获得资源|Running，执行一轮|
|Scheduled|键位冲突|记录跳过，按策略回 Scheduled 或结束，超时走失败清理|
|Running|本轮完成|释放资源，仍有预算回 Scheduled，否则经 Stopping 到 Completed|
|Scheduled / Running|暂停或默认失焦|清理持键后 Paused，记录剩余时间及原因|
|Paused|所有暂停原因解除且目标有效|Scheduled，按需求中的中断规则恢复|
|任一活动态|取消、急停、目标退出、超时或错误|Stopping，撤销排队，清理后手动停止回 Idle，异常到 Failed|

全局暂停同时禁止新启动。全局恢复只删除全局原因，不清除手动或失焦原因。睡眠恢复后保留人工确认原因，丢弃积压，不追赶。应用退出时先禁止新命令，等待调度清理，再注销热键、钩子和托盘，刷新配置并回收线程。

固定频率用起点加周期序号计算，过期槽按跳过或有界排队处理，满时丢新并计数；固定延迟从本轮完成后计时，无自身重叠。冲突跳过以当前槽为基准等待下个周期，禁止立即重试。持续时长到期中断当前轮，清理优先于限速。

每轮预先收集含调用和循环的按键并一次性独占，失败整轮跳过。指针定位和点击共用光标资源，组合键修饰键影响其他输入，相关轮次采用额外互斥。保守预留可能降低并发度，但避免局部执行和死锁。预留表不能用于发送释放，只有实际按下表可用于清理。

## Windows 边界

- 普通组合键用 [RegisterHotKey](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registerhotkey) 和 MOD_NOREPEAT。规范化修饰键后检测重复、系统保留键和跨任务冲突。修改快捷键先尝试注册，失败保留旧绑定；急停不可用时禁止启动。拒绝会模拟已注册热键主键的动作，防止 WM_HOTKEY 误触发，切换配置时重新校验。
- 按住和侧键需要按下与释放边沿，使用低级钩子并过滤 [键盘注入标志](https://learn.microsoft.com/en-us/windows/win32/api/winuser/ns-winuser-kbdllhookstruct) 和 [鼠标注入标志](https://learn.microsoft.com/en-us/windows/win32/api/winuser/ns-winuser-msllhookstruct)。每个绑定只走一个触发源。维护物理按键集合，重复按下忽略，主键或所需修饰键松开即取消。钩子只处理所需控制及冲突状态，录制另需显式授权。
- [SendInput](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-sendinput) 受完整性级别限制，错误码无法可靠判定 UIPI。发送数量不足即停止并显示可能原因。发送前检查实键占用，用户接管时停止相关任务，实键仍按下时抑制模拟抬起并等待物理释放。检测不可靠时禁止继续该键，明确提示。所有 unsafe 集中于平台层并说明指针寿命、布局和线程约束。
- 绑定时以进程名、路径或窗口标题筛选，多个候选要求选择。运行时校验窗口句柄、PID 与进程创建时间，退出监听独立于是否暂停。每批发送前复查前台，清理释放允许在失焦后执行。配置自动匹配歧义时不切换。按显示器 DPI 将界面点转换成物理像素，绝对位置按虚拟桌面边界含负原点归一化，显示器变化后重新验证。

## 页面与交互

左栏导航，顶部显示当前配置、目标、暂停操作和红色「全部停止」及其快捷键。底栏显示活动数、实测频率、保存状态和最近错误。窄窗口收起导航文字，详情改用抽屉，急停始终可见，录制时顶部持续显示录制状态与结束按钮。

|页面|主路径|
|---|---|
|任务管理|新建 → 选择窗口 → 选键及间隔 → 设置触发与上限 → 校验 → 启动。列表显示状态、下次执行倒计时、剩余量、成功与跳过数，选中后右侧编辑，高级区设置优先级和超时。|
|宏编辑器|左侧动作库，中间可拖排的嵌套序列，右侧属性。支持复制、删除、撤销、重做。默认模拟预览，真实单步或整段测试需用户明确点击并确认目标，按下测试结束自动释放。|
|配置管理|配置及分组列表 → 窗口匹配预览 → 复制或导入差异预览 → 确认。删除前列出受影响引用，提供导出与备份恢复。|
|运行日志|按任务、时间和级别筛选，展示错误原因、跳过、频率、延迟分布、CPU 和内存。默认不保留输入内容。|
|软件设置|主题、语言、托盘、开机启动、热键录入、安全限制。录入时屏蔽任务启动，急停仍有效，显示注册结果。|

建议采用 8 pt 间距网格、8 pt 圆角、14 pt 正文与 20 pt 页标题。深色背景 #111318、面板 #1B1F27、正文 #F1F4FA、强调色 #86B4FF。中文优先系统微软雅黑，图标采用统一线宽并带文字或提示。状态以图形、文字和颜色共同表达。所有文案使用资源键，浅色与系统主题采用同一套语义颜色。
