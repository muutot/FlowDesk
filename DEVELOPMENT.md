# FlowDesk 项目开发规范

本文件记录 FlowDesk（keymouse_monitor）仓库当前实际遵循的开发约定，供 AI 助手与开发者使用。与 `AGENTS.md` 的硬约束冲突时，以 `AGENTS.md` 为准。

## 1. 项目定位与分层

- 产品是 Windows 上的 Tauri 2 + React 19 + Rust 桌面应用「FlowDesk 流迹」，私密的本地键鼠输入洞察工作台；同时保留兼容 HTTP/SSE 的 `flowdesk-service` 命令行程序。默认启动原生桌面窗口，不打开 localhost 网页。
- 主要目录：
  - `frontend/`：React + TypeScript 工作台，包含统计、悬浮总览、待办、一日时间线与本地日报卡；通过 `@tauri-apps/api/core` 的 `invoke`/事件与桌面层通信。
  - `src-tauri/`：Tauri 窗口、托盘、单实例、命令与事件分发；`main.rs` 保留模块声明，并在 `app::run()` 之前把 `--mcp-stdio` 分流到 `flowdesk::mcp::run_stdio`（不初始化 Tauri、单实例、窗口、托盘、通知或日志），启动与 `#[tauri::command]` 的 `generate_handler!` 注册在 `app.rs`，命令按领域拆分在 `commands/`。
  - `src/`：核心编排 crate `flowdesk`（`runtime/`、`api/`、`config`、`security` 与 `flowdesk-service` 入口），`runtime.rs`/`api.rs` 是薄门面，子模块按职责放在同名目录；`lib.rs` 重导出各领域 crate 的模块。`src/timeline.rs` 是只做聚合的时间线/日报构建器，`runtime/timeline_api.rs` 负责从已有存储汇集单日数据并调用它；`src/mcp/` 是独立的本地只读 MCP stdio 入口（协议、临时快照与五个只读工具）。
  - `logging/`、`db/`、`todo/`、`activity/`、`capture/`：按领域拆分的 Rust crate（日志、数据库、待办/会议/提醒、活动分析、采集与采样）。
  - `common/`：键位映射、配置、加密等共享代码；`rawinput/`：Windows Raw Input 后端；`tools/`：命令行验证工具。
  - `scripts/smoke-desktop.mjs`：真实 WebView2 → IPC → Rust → SQLite 冒烟测试，使用隔离数据库。
- 新功能先判断归属：纯展示/交互放 `frontend/`（通用组件放 `frontend/components/`，由 `components.tsx` 统一导出）；窗口、托盘、权限等桌面集成放 `src-tauri/`；采集、统计、存储、导入导出放 `src/`，让桌面层只做薄封装。不要让 `src-tauri` 直接堆积业务算法，也不要让前端绕过命令直接访问数据库。

## 2. 工作区安全规则

- 禁止使用 Computer Use、浏览器自动化、UI 驱动或其他桌面控制工具；只通过源码、日志、单元测试和命令行诊断验证。
- 不要关闭、杀死、重启或操作用户正在运行的应用。只允许隔离、自终止且使用独立数据库的命令行测试实例；不要向用户桌面注入输入。
- 保留现有数据库及 WAL/SHM 文件和所有无关的暂存/未暂存改动。不要为了绕过低完整性启动而改数据目录 ACL 或自动提权。
- 如果工作区输出继承了 Windows Low 强制标签，把副本部署到普通输出目录做命令行验证；不要重写工作区或数据目录的标签/ACL。仅从普通终端启动并不能修复 Low 标签的可执行文件。
- 动手前先看 `git status`、`git diff`（含 `--cached`）和当前磁盘内容，识别并存改动；不覆盖、回退不属于本次任务的修改。报告时区分本次改动与并存改动。
- 排查/审计结论先用真实代码路径复现（临时探针、一次性测试、实测日志），区分「已复现必须修」和「确认存在但不修」，确认后再逐项修，不扩大范围。

## 3. 命名与版本

- 产品显示名统一为「FlowDesk 流迹」；新代码标识符使用 `flowdesk`/`FlowDesk`，不再引入 `keymouse`、`input_desktop` 等旧品牌。兼容旧值只在读取/迁移路径中保留。
- 版本号目前为 `4.1.0`。发布统一使用两阶段脚本 `node scripts/release.mjs <version|patch|minor|major>`：它会同步 `version`、`package.json`、`package-lock.json`、`Cargo.toml`（workspace 与 `src-tauri/`）、`Cargo.lock`（仅根包 `flowdesk`/`flowdesk-desktop` 的版本行）、`src-tauri/tauri.conf.json`、`README.md` 示例/结构说明、`DEVELOPMENT.md` 本节版本号、`CHANGELOG.md`（把 `[Unreleased]` 改为目标版本）、`static/icon/app.rc`（`FILEVERSION` 与 `PRODUCTVERSION`）以及 `RELEASE.md`；12 个发布文件之外不得进入发布提交。`scripts/check-release-version.mjs` 与 `scripts/docs-consistency.test.mjs` 校验这些锚点、`RELEASE.md` 格式与提交链接，`scripts/validate-release-version.mjs` 在 CI 中复核 tag 身份；详细流程与回滚见 `docs/RELEASE.md`，速查见 `.agents/skills/flowdesk-release/SKILL.md`。
- 提交信息使用 Conventional Commits 英文小写祈使句：`type(scope): summary`（如 `feat(todos): add Markdown export`），允许的 type 为 `feat`、`fix`、`docs`、`refactor`、`style`、`perf`、`test`、`chore`、`build`、`ci`、`revert`；发布提交固定为 `chore(release): bump version to X.Y.Z`。`npm run hooks:install`（`npm install` 的 `prepare` 也会调用）安装 `.githooks` 下的 commit-msg 与 pre-commit 检查，CI 对 PR 运行同一提交信息规则。
- `CHANGELOG.md` 顶部按版本记录用户可见变更并附 commit 短哈希；开发期间写入 `## [Unreleased]`，功能性提交顺手更新对应条目，发布时由 `scripts/release.mjs` 统一改名。`RELEASE.md` 是 GitHub Release 正文的唯一来源，按 `.agents/skills/flowdesk-release/release_template.md` 手工整理，不能用原始 changelog 代替；`node scripts/changelog.mjs --from v<旧版本> --to HEAD` 可打印提交草稿（只读）。推送 `vX.Y.Z` tag 后 CI 以 `RELEASE.md` 为正文先建 draft，全部校验、测试与构建成功后由独立任务公开并上传产物。

## 4. 前端（React + TypeScript）

- 使用严格 TypeScript（`tsconfig.json` 的 `strict: true`，ES2022/ESNext/bundler 模式）；公共 API 与持久化结构定义在 `frontend/types.ts`，复杂逻辑抽到纯函数模块（`todos.ts`/`meetings.ts`、`lib.ts`、`appearance.ts`、`windowDrag.ts` 等，较大的模块由同名目录拆分并以 `todos.ts`/`meetings.ts` 统一重导出）并配套测试；`App.tsx`、`TodoPage.tsx`、`TodoDetail.tsx`、`TodoMeetings.tsx` 只做组合与状态编排，页面区块、弹窗与状态机放在同目录的组件和 `use*` hook 中，`service.ts` 与 `components.tsx` 是统一出口。
- `npm run format` 使用 Prettier（双引号、两空格缩进），提交前格式化改过的 TS/TSX/CSS 文件；`npm run check` 跑 `tsc --noEmit` 与 Vitest。
- 测试文件与被测文件同目录，命名 `*.test.ts` / `*.test.tsx` / `*.test.mjs`。纯算法优先写行为测试；确需验证组件布局或 CSS 时，现有仓库允许读取源码断言的轻量 `.mjs` 测试，但新逻辑仍以可导出的纯函数或渲染测试为主。
- 新增 UI 保持无障碍：`aria-label`、`role`、`aria-pressed`/`role="switch"`、键盘可达操作；尊重系统「减少动态效果」偏好（`prefers-reduced-motion`）。窗口拖动使用专门的 `WindowDragRegion`，不要覆盖可交互控件。
- 前端必须兼容浏览器预览与桌面两种运行方式：`service.ts` 中 `desktop = isTauri()`，非桌面时用 demo 数据或 fixture。桌面专属 `invoke` 要用 `if (service.desktop)` 或同样方式守卫，不要在浏览器路径直接调用 Tauri API。
- IPC 命令名与 Rust `#[tauri::command]` 函数一一对应，参数用 camelCase 对象传入；事件用 Tauri `listen()`，effect 清理时必须取消监听（参见 `App.tsx` 对 listen promise 竞态的注释）。前端不假设报表立刻到达，使用版本号/基线防止慢报表回退。
- 一日时间线由 `DayTimelinePage.tsx` 编排、`dayTimeline.ts` 提供可测试的定位/格式化/小时详情纯函数；日报卡由 `DailyReportCard.tsx` 渲染，`dailyReport.ts` 按隐藏状态纯函数生成布局与 Markdown/纯文本，`dailyReportPng.ts` 先生成固定宽度 1080px 的绘制模型再由 `drawReportPng` 输出，确保复制与导出只包含可见项。时间线/日报页面不得新增 `setInterval`、轮询或网络请求；日期切换与卸载必须取消在途请求，避免旧日期结果覆盖。前台区段与小时聚合降级必须显著区分，三个时间口径（前台、输入活跃、任务会话）始终独立展示，不合成单一分数。浏览器预览使用 `service/demo/timeline.ts` 的确定性示例，桌面端经 `get_day_overview` 读取真实数据。
- 快速捕获窗由 `main.tsx` 按 `location.hash === "#capture"` 渲染 `QuickCapturePage.tsx`，纯逻辑放在 `quickCapture.ts`：折叠状态只把标题字面量作为 `createTodo` 入参（不解析自然语言、不提交隐藏字段）；展开后才带计划/截止/优先级/备注，沿用现有长度上限、字符计数与日期/时间校验。`StartupSettings.tsx` 与 `useDesktopSettings.ts` 管理开关与快捷键并通过 `quick-capture-status` 事件同步注册状态；捕获页 `Esc` 用 `consumeEscape` 让日期弹层优先消费，失焦由桌面层关闭并销毁 WebView，`hide_quick_capture` 等桌面调用必须用 `service.desktop` 守卫并保留浏览器预览文案。
- 周/月报由 `PeriodReportPage.tsx` 编排、`periodReport.ts` 提供可测试的日历日期键（UTC 日历算术，不受本地 DST 偏移影响）、周期边界/ISO 周键、窗口与等长对比、门槛、快照聚合、指标差值和 Markdown/纯文本导出纯函数；演示模式由 `service/demo/periodReport.ts` 在内存中维护快照与周回顾。界面不新增 `setInterval`、轮询或后台任务，打开/切换周期时按需调用 `open_period_report` 并用请求序号忽略过期响应；周回顾决定由 `useWeeklyReviewDialog.ts` 串行调用 `get_weekly_review`/`save_weekly_review`，只写独立存储不修改待办。打印样式集中在 `reports.css` 的 `@media print`。
- 待办数据模型有版本化 JSON schema（当前 `TODO_SCHEMA_VERSION = 11`，见 `todo/src/todo.rs`）；前端字段、导出/导入格式与 Rust 结构必须一起更新，并为旧文件迁移补测试。
- 重复规则模型集中在 `common/src/recurrence.rs`（Rust）与 `frontend/recurrence.ts`（TypeScript）：统一每天/每周多选/每月按日·第 N 个周几·最后一天、按截止日或完成日基准、落后策略（保留全部/只保留最新/等完成再做）、次数/截止日期结束条件、暂停与未来三次预览，两端用同一组测试向量覆盖闰年、月末/最后一天、本地日界与夏令时日期换算；待办与会议共用该模型。待办 v11 以 `recurrence_series_id` + `recurrence_index` 作为生成幂等键，以 `recurrence_cursor_date` 与 `recurrence_template` 支持「仅本次」编辑和未完成实例改期，相关序列化字段随导出/导入、快照与完整归档一起迁移。

## 5. 桌面层（Tauri + Rust）

- 新命令通常是薄封装：接收 serde 参数 → `spawn_blocking` 调用 `Runtime` 方法 → 返回 `Result<Value, String>`；错误用字符串返回给前端展示，不要在命令里 `panic!`。命令加入 `main.rs` 的 `tauri::generate_handler!`。
- 托盘模式必须保持事件驱动：没有可见 WebView 时不订阅 UI 事件、不跑轮询定时器、不做动画工作。窗口关闭时销毁 WebView（`hide_main_window`/`hide_overview_panel`），重新打开时按需重建；共享状态通过 `UiEvents::sync()` 按窗口可见性启停订阅，任务随窗口销毁自动 drop。
- 键盘总数按 release 事件计数，keydown 只用于可关闭的视觉反馈；鼠标同理，`ButtonRelease`/滚轮不重复发布。实时按键数字通过约 8ms 合并批的 IPC 事件更新，不重绘整个工作台；合并时保留最新 revision（参见 `ui_events.rs` 测试）。
- 窗口位置、最大化状态与悬浮窗位置属于用户偏好，按现有机制持久化；开机自启动只写 `HKCU\...\Run`（值名 `FlowDesk`，兼容旧值），读取实际注册表状态，操作幂等且不需要管理员权限。
- 托盘左键设置保存在数据目录的 `tray-settings.json`（`TraySettingsState`，先写 `.tmp` 再 rename 原子替换，缺失或损坏时回退默认：单击打开悬浮总览开启、双击打开主界面关闭）。托盘点击由独立的 `flowdesk-tray-clicks` 线程按 `mpsc` 事件串行处理：Windows 双击会依次产生 Click Down/Up、DoubleClick 与尾部 Click Up；两项同时开启时单击在 `GetDoubleClickTime()` 加 50ms 宽限后触发，双击取消待处理单击并吞掉尾部 Up，右键与菜单操作取消待处理单击；线程空闲时阻塞在 `recv`，仅有待处理单击时使用一次 `recv_timeout`，不轮询。
- 通知依赖已注册的 AppUserModelID；新增 toast 前确认 `toast_identity.rs` 的注册流程仍有效，可用 `--notify-test` 验证链路。
- 提醒通知动作由 `reminders.rs` 在首次 toast 前注册 `register_action_types` 与 `on_action`，把插件 `ActionPerformed` 经 `reminder_actions.rs::ReminderNotificationEvent::from_performed` 交给纯边界 `apply_reminder_action`：待办提供完成/稍后 10 分钟/稍后 1 小时/明早/打开，会议不提供完成，点击通知本体按打开处理；完成与稍后只走 `TodoStore`/`SnoozeState`（`reminder-snoozes.json` 原子写入，经 `tokio::sync::watch` 交给 `todo_reminder::run` 一次性唤醒，无轮询），绝不调用打开路径；只有打开才 `PendingReminderOpen::store` 并派发 `ShowMain`，已存在主窗发 `reminder-open` 事件、新建主窗由前端 `take_pending_reminder_open` 取出并交给 `TodoPage` 定位待办/会议。Windows toast 动作回调只在通知停留屏幕期间保证，进入操作中心后不保证；真实 Win10/11 打包态的按钮显示与回传需人工验证，托盘与主窗口入口必须保持可用。
- 休息提醒由 `src/break_reminder.rs` 的纯状态机与 `src-tauri/src/break_reminders.rs` 的桌面适配层组成：状态机不读时钟、不起线程，按注入时间与输入活跃事件累计（首次输入锚定，空闲达到阈值清零），处理稍后/跳过/休息倒计时、按触发顺序保存的抑制原因栈（会议、可选任务会话、全屏、勿扰、锁屏/休眠/会话断开、手动暂停）及 60 分钟挂起上限（到期前 5 分钟提示、到期重置）；`active_meeting` 直接读取 FlowDesk 会议 occurrence（含跨午夜）。输入活跃信号由 `capture/src/listener` 的 `InputFeedback` watch 合并发布（同秒至多一次），任务会话变化由运行时 watch 发布；桌面循环以 `tokio::select!` 等待一次性 sleep、设置唤醒、输入活跃、采集暂停/会话变化与会议列表变化，仅在到点抑制判断时懒调用 `SHQueryUserNotificationState`，不轮询、不读麦克风/摄像头、不创建 WebView。提醒与警告/到期/休息结束 toast 复用通知动作注册与 `ACTION_TYPE_BREAK`（现在休息/稍后 5、10、15 分钟/本次跳过），动作回调无窗口直接驱动状态机；`break-reminders.json` 原子保存开关、时长与今日计数，跨日只清零计数。
- 全局快速捕获状态在 `quick_capture.rs`：快捷键校验（必须含修饰键并规范化）、`quick-capture.json` 原子持久化与注册状态；由于插件注册会阻塞等待主线程，初始注册由 `RunEvent::Ready` 经 `spawn_blocking` 启动，设置命令也走 `spawn_blocking` 并在变更后广播 `quick-capture-status`，归档恢复后调用 `apply_registration` 重新应用。`windows.rs::show_quick_capture` 复用/创建 `"capture"` 窗口（`index.html#capture`，`plan_capture_rect` 靠近光标并限制在当前显示器），关闭请求与失焦经 `DesktopAction::CloseQuickCapture` 调用 `destroy_ui(app, "capture")` 销毁 WebView，保持托盘零 WebView；该窗口的最小权限只放在 `capabilities/capture.json`。托盘菜单「快速添加待办」与全局快捷键共用 `OpenQuickCapture`。`cli.rs` 的 `parse_launch_args` 与 `single_instance_action` 必须保持 `--tray`/冒烟模式独立，并忽略已实现的 `--mcp-stdio` 参数（单实例转发时不弹主窗口）；`main.rs` 在 `app::run()` 前分流到只读 stdio 入口。

- 本地只读 MCP 由 `src/mcp/` 实现：`main.rs` 的 `mcp_stdio_exit_code` 在 `app::run()` 之前检查 `--mcp-stdio`，通过 `flowdesk::mcp::mcp_data_root` 解析 `--data-dir <path>` / `--data-dir=<path>`（缺省为 exe 同级目录，缺值退出码 2），再调用 `run_stdio`。`protocol.rs` 只处理 stdin/stdout 换行分隔的 JSON-RPC 2.0（`initialize`、`ping`、`tools/list`、`tools/call`，忽略 notification，EOF 退出码 0），不启动线程、定时器、Tauri 或监听端口。`tools.rs` 只暴露五个带 `readOnlyHint: true` 的只读工具，复用现有 Rust 聚合口径（活动/前台/网络/时间线/周回顾），限制 `MAX_RANGE_DAYS=92`、`MAX_TOP_N=20`、`MAX_RESPONSE_BYTES=64 KiB`，缺失/损坏/过新数据失败关闭并返回 `status`/`no_data`/`unknown_seconds`/`null`。`snapshot.rs` 只读临时快照，绝不把源数据目录传给 SQLite。
- 一日时间线命令 `commands/timeline.rs::get_day_overview` 是薄封装：接收 `date`，把待办与会议存储的当前列表连同运行时数据交给 `Runtime::day_overview`（内部 `spawn_blocking`），返回 `DayOverview`；聚合语义全部留在 `src/timeline.rs` 与 `runtime/timeline_api.rs`，命令不新增轮询或定时器。
- `capabilities/*.json` 只开放必需权限；不要扩大 fs/dialog/shell 权限范围。`fs:allow-write-file` 仅用于把本地渲染的日报 PNG 字节写入用户在保存对话框中选择的路径，文字复制与导出沿用已有权限。

## 6. Rust 核心、数据与兼容性

- Rust workspace 按领域拆分为 `flowdesk-log`（日志宏与轮转）、`flowdesk-db`（SQLite/MongoDB 后端与同步日志）、`flowdesk-todo`（待办/会议/提醒）、`flowdesk-activity`（活动模型、分析与归档）、`flowdesk-capture`（键鼠监听、前台时长、分类与网络采样），根 crate `flowdesk` 只保留配置、安全、运行时与兼容 API 并以 `flowdesk::*` 重导出各领域模块；另有 `flowdesk-desktop`、`flowdesk-common`、`flowdesk-rawinput` 和工具 crate。默认构建目标是 `src-tauri`。release profile 使用 `panic = "unwind"`，让 `spawn_blocking` 能捕获保存/DDL 错误并完成最终保存，不要改成 `abort`。
- 采集与存储分离：`capture/src/listener/` 负责事件与计数，`activity/src/data/` 与 `src/runtime/` 负责聚合、保存、报表与备份；`db/` 同时支持 SQLite 宽表/旧格式和可选 MongoDB。新增字段要兼容旧表：`PRAGMA table_info` 检测后用 `ALTER TABLE ... ADD COLUMN`，不要在事务内执行脆弱的 DDL。
- 禁止采集或持久化输入文本、窗口标题等隐私数据；分钟活动只记录聚合计数（`activity/src/analytics.rs` 顶部约定）。
- MCP 只读快照（`src/mcp/snapshot.rs`）：设计验证实测 SQLite 以只读模式直接打开持有 WAL 写入连接的数据库仍会改写 `-shm` 文件，因此每次工具调用都创建进程独占临时目录（`TempGuard` 负责清理），只复制主库、`-wal` 与 `-journal`（不复制 `-shm`），校验长度、mtime、SHA-256 与文件集合稳定，遇到共享冲突有界重试；SQLite 只打开临时副本并执行 `quick_check`、`PRAGMA user_version <= 1`、必需表检查。`SessionStore::open_snapshot` 不执行 `recover_interrupted`，运行中会话按调用时刻计算已用时间，源库保持不变。JSON 文件（`todos.json`/`meetings.json`/`privacy-settings.json`）通过 `todo::normalize_import_text`/`meeting::normalize_archive_text` 等无写入规范化读取，对 Windows 原子替换窗口和短暂共享冲突做有界重试；版本过新返回 `schema_too_new`，损坏、缺表或隐私文件不可读失败关闭（`schema_corrupt`/`privacy_settings_invalid`/`privacy_settings_unreadable`），不会把忽略列表当空。所有输出排除忽略应用，绝不返回待办标题/备注/标签/进展、会议文字、路径、token、配置或网卡信息。
- 提醒稍后状态 `reminder-snoozes.json`、快速捕获设置 `quick-capture.json` 与休息提醒 `break-reminders.json` 位于数据目录；完整归档以 `reminder_snoozes` v1、`quick_capture` v1 与 `break_reminders` v1 导出/恢复，恢复前规范化 snooze（清理过期与不匹配键）、快捷键（非法值拒绝）与休息时长（越界钳制），恢复后重新加载并重新注册全局快捷键（失败仅警告）及休息提醒状态（今日计数仅当天有效），缺少模块的旧归档保留本机当前值，模块版本高于 v1 或内容非法时拒绝恢复。
- 周/月报快照与周回顾决定集中在 `src/period_report.rs`：快照聚合复用 `timeline::build_day_facts`（按本地日历日归属待办 `done_at` 并冻结当时的应用分类/名称/颜色与口径 v1），`Runtime::open_period_report` 仅在打开或手动重新生成时读取既有运行时/待办/会议数据，按周期键保留最新与历史版本并原子写入 `reports.json`，不启用后台任务；周回顾以 `week_start`（周一）归一化保存，`normalize_period_reports_text` 与 `period_report::tests` 覆盖门槛、进行中等长对比、跨年/闰年/跨时区边界、旧快照保留与非法内容拒绝。完整归档新增 `period_reports` v1 模块（`reports.json`），恢复时规范化并保留缺失模块的本机报告存储。
- 网络月度预算由 `capture/src/network_monitor/budget.rs` 的纯状态机实现，状态仅含按周期起始日索引的已触发阈值（最多保留 24 个周期），阈值与预测评估只在现有网络采样线程成功写入/更新流量时调用，不新增线程或定时器；暂停、离线、无新流量或关闭预算时不评估。配置与已触发状态原子保存在 `network-settings.json`，完整归档以可选 `budget` 字段导出/恢复（旧归档缺失时保留本机预算）；桌面端 `src-tauri/src/network_budget.rs` 复用提醒开关与 AUMID toast，托盘通过观察者回调刷新提示与菜单，无窗口时不创建 WebView。
- 前台精确区段保存在 `db/foreground.sqlite` 的 `foreground_segments` 表（`capture/src/foreground_time/store.rs`）：新采集区段合并相邻同应用块并按本地小时/日期切分，`foreground_segments.keep_days`（1–36500，默认 180，启动时加载）只清理过期区段，日/小时聚合始终保留。只有该日精确区段总量与小时聚合一致时才输出 `granularity="segments"`，否则回退 `hourly` 并标记 `aggregate_only=true`；历史日期不回填区段。完整归档包含 `foreground_segments` v1 模块，旧归档缺少该模块时仍可恢复，`replace_hourly` 会在归档涉及日期清除无法重建的精确区段，模块版本高于 v1 时拒绝恢复。时间线查询只读现有存储与待办/会议/会话元数据，无额外采集或定时任务。
- 备份/恢复按日期与分钟-应用覆盖，重复恢复不累加；两个数据库的恢复不是跨库原子事务，失败要可重试并在备份中标注 `unflushed_snapshot` / `save_error`。
- 自动保存由首个待保存事件开启固定窗口，空闲时没有周期性定时器；保存失败重试并在退出前再保存。「保存并退出」失败时保留进程。
- 权限不足时 fail closed 并给出诊断，不自动提权、不修改 ACL、不清空数据库、不删除 WAL/SHM。`--diagnose` 只输出权限信息，不打开界面、不启动监听、不写数据库。
- 发布二进制必须保持 SSE2 基线，CI 有「disallow AVX-512」守卫；新增原生依赖或编译选项时不要引入 zmm/k 指令。

## 7. 验证流程与命令

在普通输出目录运行（避免工作区 Low 标签问题）：

```powershell
npm run check                         # tsc --noEmit + Vitest 前端测试
npm run build                         # 生产前端构建
cargo test --workspace                # Rust 全 workspace 测试
cargo build -p flowdesk-desktop --features custom-protocol
npm run test:desktop                  # 真实 WebView2 IPC 冒烟（隔离数据库、自终止）
npm run dist                          # 生产桌面程序与 NSIS 安装包
node scripts/check-release-version.mjs  # 版本锚点、CHANGELOG 与 RELEASE.md 校验
node scripts/changelog.mjs --from v<旧版本> --to HEAD  # 发布草稿摘要（只读）
```

- 修改前端逻辑至少跑 `npm run check`；修改 Rust 核心或桌面层至少跑 `cargo test --workspace`，涉及窗口/托盘/IPC 时再跑 `npm run test:desktop`（冒烟测试会通过 IPC 往返读写托盘设置并恢复原值，并检查 `get_day_overview` 返回的时间线/日报摘要与归档中的前台区段模块）。
- 发布脚本、校验脚本和工作流改动至少跑对应的 `scripts/*.test.mjs`（由 `npm run check` 一并执行）；环境 pin 改动同时跑 `scripts/toolchain-pin.test.mjs`。
- 冒烟测试使用 `build/smoke-tmp` 与 `--smoke-test`，禁止复用用户数据库，也禁止触碰运行中的实例。生产验证使用复制到普通目录的可执行文件，保留原始工作区标签。
- X1 通知动作与全局快速捕获验证记录（2027-01-02，Windows 11 Pro 10.0.29712，隔离 `--smoke-test` 实例）：`cargo test -p flowdesk-todo --offline` 209 项通过；`cargo test -p flowdesk --lib archive --offline` 20 项通过；`cargo test -p flowdesk-desktop --offline` 89 项通过；`npm run check` 138 个测试文件 / 1301 项通过；`npm run build` 通过；`npm run test:desktop` 通过（`ok=true`：完成/稍后路径无 WebView、snooze 持久化、捕获窗创建与关闭后销毁、打开动作恢复主窗并取出待处理目标；初始 `Ctrl+Shift+A` 注册成功，关闭后注销，非法快捷键被拒绝并恢复字面量创建校验；脚本提示的 `tray_visible=false` 是 Windows 11 托盘溢出区已知现象，不是回归）。单实例、`--tray` 与保留的 `--mcp-stdio` 参数互不干扰由 `src-tauri/src/cli.rs` 单元测试覆盖。真实 Win10/11 打包安装态的 toast 动作按钮显示与操作中心回调未在本次自动化中手动验证（仓库禁止 UI 驱动），需在打包发布前人工确认；托盘/主窗口降级入口始终可用。
- X2 本地只读 MCP / Agent Skill 验证记录（2027-01-02，Windows 11 Pro 10.0.29712）：`cargo test -p flowdesk --lib mcp --offline` 24 项通过（覆盖五个工具黄金输出、范围/响应上限、运行中 WAL 写入与关闭两种状态、未提交事务隔离、源 DB/WAL/SHM 哈希与 mtime 不变、`todos.json` 并发原子替换、schema 过新/损坏/缺表/隐私文件失败关闭、忽略应用与敏感字段零泄露、缺少模块降级、协议分帧与 EOF）；`cargo test -p flowdesk-desktop --offline` 89 项单元测试 + `tests/mcp_stdio.rs` 3 项集成测试通过（真实构建的 `flowdesk-desktop --mcp-stdio` 无窗口启动、文件不变、EOF 退出码 0、非法 `--data-dir` 退出码 2）；`cargo build -p flowdesk-desktop --features custom-protocol --offline` 通过且 `mcp/SKILL.md`、`mcp/config.example.json` 复制到输出目录 `mcp/`；命令行隔离数据目录实跑 `--mcp-stdio` 返回 5 个只读工具、隐私声明与 `titles_included=false`，退出码 0 且源文件字节/mtime 不变、目录无新增文件。`cargo test --workspace --offline` 其余 185 项 flowdesk 库测试与全部子 crate（todo 209、activity 51、capture 115、common 48、db 92、log 19、rawinput 2 等）通过；唯一失败为既有的日期相关测试 `runtime::network::tests::import_traffic_monitor_history_replaces_file_dates_and_keeps_other_days`（当天为 2027-01-02，测试固定起始 2026-01-01 到当天含端点共 367 天，超过网络报表一年上限导致每日序列为空），与 X2 改动无关，未修改该测试。`npm run check` 139 个测试文件 / 1306 项通过；`npm run build` 通过；`npm run test:desktop` 通过（`ok=true`；已知 `tray_visible=false` 为 Windows 11 托盘溢出区现象）；`node scripts/check-release-version.mjs` 与 `git diff --check` 通过。
- X3 网络月度配额与阈值提醒验证记录（2027-01-02，Windows 11 Pro 10.0.29712，隔离 `--smoke-test` 实例）：`cargo test -p flowdesk-capture --offline` 131 项通过（2 项忽略，新增 16 项预算状态机与监控器测试，覆盖每阈值每周期一次、跨周期重置、时间回拨/跨周期隔离、合计/下载/上传口径、80%/100%/预测按序触发、近 7 日与当前周期速率预测的稀疏数据门槛、关闭/零额度不触发、周期起始日钳制与闰年、已触发状态裁剪与旧设置兼容、暂停/离线/无流量/关闭预算的采样门控、设置与提醒状态跨重启持久化及归档恢复）；`cargo test -p flowdesk --lib --offline` 187 项通过，唯一失败仍为既有的日期相关测试 `runtime::network::tests::import_traffic_monitor_history_replaces_file_dates_and_keeps_other_days`（当天为 2027-01-02，固定范围 2026-01-01 至当天含端点共 367 天超过一年上限），与 X3 无关未修改；`cargo test -p flowdesk-desktop --offline` 93 项单元测试 + `tests/mcp_stdio.rs` 3 项集成测试通过（含通知文案/提醒开关/托盘预算进度测试）；`npm run check` 139 个测试文件 / 1321 项通过；`npm run build` 通过；`cargo build -p flowdesk-desktop --features custom-protocol --offline` 通过；`npm run test:desktop` 通过（`ok=true`，新增预算 IPC 启用/重置/恢复往返通过；已知 `tray_visible=false` 为 Windows 11 托盘溢出区现象）；`node scripts/check-release-version.mjs` 与 `git diff --check` 通过。
- X4 可选休息提醒验证记录（2027-01-02，Windows 11 Pro 10.0.29712，隔离 `--smoke-test` 实例）：`cargo test -p flowdesk --lib break_reminder --offline` 17 项假时钟测试通过（活跃累计与一次性到点、空闲重置、稍后/跳过、休息起止与今日次数、各抑制来源与可选任务会话抑制、提前警告与挂起上限到期、抑制提前解除、抑制期间空闲取消、跨日仅清零计数、设置校验与 next-wake 覆盖、会议 occurrence 含跨午夜）；`cargo test -p flowdesk-capture --offline` 132 项通过（2 项忽略，含输入活跃 watch 同秒合并与忽略应用/暂停门控不发布活动信号）；`cargo test -p flowdesk --lib archive --offline` 21 项通过（含 `break_reminders` v1 导出/预览/恢复与旧归档兼容）；`cargo test -p flowdesk --lib --offline` 204 项通过，唯一失败仍为既有的日期相关测试 `runtime::network::tests::import_traffic_monitor_history_replaces_file_dates_and_keeps_other_days`（当天为 2027-01-02，固定范围 2026-01-01 至当天含端点共 367 天超过一年上限），与 X4 无关未修改；`cargo test -p flowdesk-desktop --offline` 98 项单元测试 + `tests/mcp_stdio.rs` 3 项集成测试通过（含默认关闭/损坏不启用、原子保存、通知状态映射、文案说明、无窗口通知动作驱动状态机）；`npm run check` 141 个测试文件 / 1333 项通过；`npm run build` 通过；`cargo build -p flowdesk-desktop --features custom-protocol --offline` 通过；`npm run test:desktop` 通过（`ok=true`，新增休息提醒 IPC 启用/非法时长拒绝/开始结束休息/恢复往返与无窗口动作路径；已知 `tray_visible=false` 为 Windows 11 托盘溢出区现象）；`node scripts/check-release-version.mjs` 与 `git diff --check` 通过。真实 Win10/11 打包态的休息提醒 toast 动作按钮显示与回传仍需人工确认（仓库禁止 UI 驱动）。
- X5 待办重复语义升级验证记录（2027-01-02，Windows 11 Pro 10.0.29712，隔离 `--smoke-test` 实例）：`cargo test -p flowdesk-common --offline` 56 项通过（含共享重复规则 8 项：每周多选与间隔、每月锚点闰年/短月、最后一天/第 N 个周几、按完成日、落后策略、结束次数/日期、暂停与预览、本地日界与夏令时）；`cargo test -p flowdesk-todo --offline` 223 项通过（新增重复测试覆盖闰年与月末/最后一天、周多选、按完成日、重开再完成幂等、迟到完成三种策略、结束条件与暂停恢复、仅本次/本次及以后编辑及子项清理、导出导入/快照/归档字段、v10 旧文件元数据与模板迁移、非法选项导入与预览拒绝、每月最后一天/第 N 个周几不被误补锚点）；`cargo test -p flowdesk-capture --offline` 132 项通过（2 项忽略）；`cargo test -p flowdesk --lib archive --offline` 23 项通过（新增 v11 重复字段归档往返与旧 v10 归档补齐系列元数据）；`cargo test -p flowdesk --lib --offline` 206 项通过，唯一失败仍为既有的日期相关测试 `runtime::network::tests::import_traffic_monitor_history_replaces_file_dates_and_keeps_other_days`（当天为 2027-01-02，固定范围 2026-01-01 至当天含端点共 367 天超过一年上限），与 X5 无关未修改；`cargo test -p flowdesk-desktop --offline` 98 项单元测试 + `tests/mcp_stdio.rs` 3 项集成测试通过；`npm run check` 145 个测试文件 / 1385 项通过（新增前端共享规则向量、待办排期/草稿/校验、详情 SSR 与演示模式端到端测试，`myDay`/`taskSessions`/`mcp` 版本断言更新为 v11）；`npm run build` 通过；`cargo build -p flowdesk-desktop --features custom-protocol --offline` 通过；`npm run test:desktop` 通过（`ok=true`，新增重复待办创建、下一实例生成、重开再完成幂等、仅本次保留模板与最后一天规则 IPC 往返；已知 `tray_visible=false` 为 Windows 11 托盘溢出区现象）；`node scripts/check-release-version.mjs`、Prettier 与 `git diff --check` 通过。
- X6 周/月报归档与周回顾打通验证记录（2027-01-02，Windows 11 Pro 10.0.29712，隔离 `--smoke-test` 实例）：`cargo test -p flowdesk --lib period_report --offline` 7 项通过（跨越年/闰年/ISO 周键、进行中 week/month 等长已结束对比与上月不足时回退、周 3/月 10 活跃日门槛与短笺、口径冻结、旧快照保留、非法周回顾/schema 拒绝与单周期快照上限）；`cargo test -p flowdesk --lib runtime::reports --offline` 3 项通过（分类改名/改色后快照冻结、重生成保留旧版本、`reports.json` 独立存储且不生成/不改写 `todos.json`、数据不足短笺、周回顾持久化与归一化拒绝）；`cargo test -p flowdesk --lib day_facts_attribute --offline` 1 项通过（UTC 时间戳的完成待办按本地日历日归属，不串到上一天）；`cargo test -p flowdesk --lib archive --offline` 23 项通过（`period_reports` v1 导出/预览/恢复及日期范围/条数）；`cargo test -p flowdesk --lib --offline` 217 项通过，唯一失败仍为既有的日期相关测试 `runtime::network::tests::import_traffic_monitor_history_replaces_file_dates_and_keeps_other_days`（当天为 2027-01-02，固定范围 2026-01-01 至当天含端点共 367 天超过一年上限），与 X6 无关未修改；`cargo test -p flowdesk-desktop --offline` 98 项单元测试 + `tests/mcp_stdio.rs` 3 项集成测试通过；`npm run check` 147 个测试文件 / 1399 项通过（新增 `periodReport.test.ts` 14 项与 `periodReportUi.test.tsx` 静态渲染覆盖工具栏/历史快照/短笺/并排周回顾/加载错误空状态）；`npm run build` 通过；`cargo build -p flowdesk-desktop --features custom-protocol --offline` 通过；`npm run test:desktop` 通过（`ok=true`，新增周报首次生成/重复打开同版本/重生成保留旧版本、月报生成、周回顾保存读取与归档 `period_reports` 模块预览恢复往返；冒烟隔离库首周活跃日不足走短笺路径，已知 `tray_visible=false` 为 Windows 11 托盘溢出区现象）；`node scripts/check-release-version.mjs`、Prettier 与 `git diff --check` 通过。
- 审计/修复流程：先复现问题 → 明确影响与必要性 → 逐项修 → 补回归测试 → 运行对应检查 → 汇报验证结果与未修项原因。

## 8. 文档与交接

- `README.md` 包含启动、托盘行为、构建检查、配置表、API/SSE、导出格式、数据持久化与项目结构；新增用户可见功能或配置项时同步更新。`scripts/docs-consistency.test.mjs` 校验 README/DEVELOPMENT 的日志枚举、日志路径语义、`update_mode` 说明、`rawinput` 描述、E2E 说明与 schema 版本同源码一致。
- `AGENTS.md` 是硬性工作区约束；`TODO.md` 记录已完成事项清单；`CHANGELOG.md` 记录版本变更；`RELEASE.md` 是当前版本的 Release 正文；`docs/RELEASE.md` 记录完整发布流程、CI 流程与回滚步骤；`.agents/skills/flowdesk-release/` 提供发布技能与模板。这些文件需要保持与代码一致。
- 对于同一文件并存的其他人/其他会话改动，先确认归属再修改；提交只包含本任务相关文件，不把 `preview-server.log`、`*.reversed`、数据库、构建产物等未跟踪/忽略文件混入提交。
