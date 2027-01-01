# FlowDesk 下一步路线图（2027-01 竞品调研版）

> 调研日期：2027-01-01（Asia/Shanghai）
> FlowDesk 基线：v4.1.0，`65acf94`
> 范围：GitHub 同类开源/闭源产品功能调研 + FlowDesk 4.1.0 源码只读核对
> 相关文档：[TODO_ROADMAP.md](TODO_ROADMAP.md)（待办模块专项）、[README.md](README.md)、[DEVELOPMENT.md](DEVELOPMENT.md)

## 0. 一页结论

FlowDesk 4.1.0 的功能广度已经不输大多数同类本地 Windows 工具：键鼠统计与热力、前台时长与分类、每日网络总量、待办与五步周回顾、周期会议与关联待办、事件驱动托盘都在一个应用里，同时坚持不采集输入文本、窗口标题、剪贴板、鼠标轨迹和 URL/IP。

竞品调研暴露的下一阶段重点，不是再加一个独立模块，而是三件事：

1. **信任底座**：把“全局暂停”扩展为可解释的采集控制（应用排除、锁屏自动暂停），并让完整数据可归档、可恢复、可迁移。
2. **一天的闭环**：把已有待办/估时升级为任务会话计时；把分散在六个页面的数据汇成“一日时间线 + 本地日报卡”；把周回顾与通知动作串起来。
3. **安全开放**：承接 2026 Q4 起爆发的本地 MCP / Agent Skill 趋势，提供默认关闭、只读、聚合优先、fail-closed 的本地接口。先把数据可信和隐私控制做好，再谈 AI。

**建议顺序**：`N1 隐私采集控制 → N2 全量归档与恢复点 → N3 任务会话计时 → N4 一日时间线与本地日报卡`；`X3 网络月度配额` 体量小，可随时插队。`N1/N2` 分别落在采集层和数据层，可并行。

一句话产品主张：**不采集内容，也能回答“今天怎么过的”；数据留在本机，控制权也在用户手里。**

## 1. 调研方法与证据口径

- 覆盖 8 个赛道：直接键鼠统计、活动时间线/AFK、网络流量、待办/日历/会议、数据互操作/AI、回顾与目标、桌面体验/分发、健康提醒；筛选并核对约 30 个核心仓库。
- 竞品事实以 GitHub API、README、docs、源码和 Release 为准；★ 为 2027-01-01 的 API 快照，只用于发现项目，不代表市场份额或用户量。WhatPulse 客户端闭源，其能力来自官方帮助/博客与官方仓库中的翻译字符串，均按“非 GitHub 源码证据”标注。
- FlowDesk 基线由只读源码核对，覆盖 11 个模块和 10 个容易记错的问题（重复规则、快速添加入口、计时、周回顾、通知动作、暂停范围、备份范围、HTTP API、更新/多语言、托盘/页面）。未启动应用、未操作界面、未读取或修改任何数据库。
- **局限**：没有运行任何竞品；Snoop、Katsudo、Xi、ClickPulse 等仓库很新、迭代极快，功能可能随版本变化；macOS/Linux/Android 特性不默认视为 Windows 可移植；星数高不等于值得照搬。
- **已做的核验修正**（写路线图时不采用原调研的误述）：
  - `ActivityWatch/aw-mcp` 仍是首版候选（未发布到 PyPI），有窗口事件/标题暴露的工具是 3/5 而非 2/5。
  - ActivityWatch 部分能力只在 `master` 合入、未进入 v0.14.6 发行版；`aw-watcher-checkin` 已归档、不再开发。
  - Vikunja 内置 MCP 自 v2.7.0 起；`weekly-review`、`plan-my-day` 等 MCP Skills 属 v2.9.x。
  - Tasks.org 主形态是 Android，桌面端只有 alpha；Nextcloud Calendar 依赖 Nextcloud 服务器；`cal.com` 的社区版 `cal.diy` 明确非生产可用。
  - 本路线图每条竞品能力都保留“已发布 / README / WIP / 仅提案”的状态区分；正文只引用对决策有意义的机制。

## 2. 竞品格局：值得借鉴的是机制，不是功能清单

| 赛道 | 核心参照（★ 2027-01-01） | 真正值得借鉴的机制 | 不照搬 / 成熟度提示 |
| --- | --- | --- | --- |
| 直接键鼠统计 | WhatPulse（闭源；官方仓库 0–1★）、Snoop 35★、Katsudo 3★、Xi 1★、ClickPulse 48★ | 应用忽略名单、锁屏/屏保自动暂停、长按与多设备口径、应用×单键下钻、快捷键组合、日/年度报告卡、本地只读查询 | Snoop/Katsudo/Xi 都是 2026 年末新建的小项目；窗口标题、网站、点击热图、鼠标里程与 FlowDesk 隐私边界冲突；不追 3D/皮肤生态 |
| 活动时间线 | ActivityWatch 20,318★、Backglance 336★、Patina 685★、Echo 265★、Focusd 51★ | 可下钻的 Timeline/Activity 视图、显式 AFK/锁屏检测、前台与活跃输入双口径、日/周报告归档、锁屏暂停 | `aw-tauri` 自述实验性、`aw-mcp` 未发布、`aw-watcher-checkin` 已归档；不引入 Backglance 的截图/OCR 或 AW 浏览器扩展的域名/标题采集 |
| 任务/日历/会议 | Super Productivity 25,088★、Vikunja 6,526★、Tasks.org 5,930★、Nextcloud Calendar 1,215★ | 任务会话计时与闲置确认（不自动扣）、通知动作（稍后/完成/打开）、完成后重复与落后策略、全局快捷捕获、结束一天/周回顾决定 | Vikunja 时间跟踪与部分能力为 Pro/AGPL；Tasks 桌面仅 alpha；Nextcloud 需要服务器；不做团队/预约页/会议录音转写 |
| 网络流量 | TrafficMonitor 47,546★、Sniffnet 44,532★、ntopng 8,445★、vnstat 1,831★ | 阈值/配额状态机（日/月预算、计费日、阈值去重、预测）、历史统计（Top 天、95th 等） | Sniffnet/bandwhich 需 Npcap/提权；ntopng Traffic Rules 属企业版；vnstat 非 Windows；TrafficMonitor 为 Anti-996 许可 + DLL 插件；不抓包、不做任务栏注入 |
| 健康提醒 | Workrave 1,870★、Stretchly 6,731★、Safe Eyes 1,791★、Yonder 23★、OpenCareEyes 149★ | 活动加权计时、空闲重置、抑制原因栈（会议/全屏/勿扰/锁屏）、渐进且不抢焦点的卡片 + 稍后/跳过 | Safe Eyes 仅 Linux；Stretchly 自述 DND/锁屏检测“Not Reliable”；Yonder/OpenCareEyes 很新；不做强制全屏、锁键鼠、合规率 |
| 回顾与目标 | WhatPulse Wrapped、Snoop 年度手账/报告、Katsudo 日收据/周账单/年度回顾、ClickPulse 报告卡、Monkeytype 21,283★、keybr 4,940★ | 最低活跃阈值防空洞报告、封存快照、逐项隐藏的 1080px PNG、日收据/周账单、默认关闭的目标/上限、宽恕式连续天数 | Monkeytype/keybr 是云服务；不做云排行、联赛、好友、公开资料；WPM/准确率需要输入文本，与 FlowDesk 边界冲突 |
| 数据互操作与 AI | `ActivityWatch/aw-mcp` 1★（WIP）、Super Productivity 本地 MCP、Vikunja MCP + Skills、WhatPulse 只读 SQLite Skill | fail-closed 聚合（低质量/陈旧返回 unknown 而不是结论）、只读工具注解、作用域 token/工具白名单、恢复点、脱敏导出、可往返归档、Skill 提示词模板 | WhatPulse 整库开放与“把库同步到云给远程 AI”是反例；`aw-mcp` 仍返回窗口事件；SP 的固定回环端口与无自动更新是教训；不做 op-log/CRDT |
| 桌面/分发 | Tauri 官方插件（updater 2.14.1、global-shortcut 2.4.1、notification 2.8.1、window-state 2.5.1、positioner 2.4.0）、Snoop/Katsudo/Xi/ClickPulse | 更新清单+包双验签、版本绑定防降级、staged 复验、显式安装；通知动作/点击回调（桌面自 2.6.0 起）；全局热键；轻量首启；跟随系统回退英文 | 更新包签名≠Windows Authenticode，SmartScreen 仍在；Snoop 的管理员自启/提权 helper 不学；不注入任务栏、不做 DLL 插件、不维护 16 套主题 |

### 2.1 2026 年出现的六个信号

1. **输入追踪已经商品化，竞争转向解释与回顾**：2026 年末 Snoop、Katsudo、Xi、key-heat 等集中更新，热力图本身不再稀缺；日/周报告、收据、年度手账和可分享卡片成为新的留存点。
2. **MCP 与 Skills 成为任务/活动工具的新接口层**：Super Productivity、Vikunja 在 2026 Q4 落地本地/服务端 MCP，WhatPulse 早已发布 SQLite Skill；共同方向是 read-only 优先、作用域凭据、响应上限、工具白名单、失败关闭，同时公开承认“本地存储不等于模型不外发”。
3. **隐私控制从“默认不采集”升级为“用户可控制”**：忽略名单、锁屏暂停、隐私窗口、排除网卡、本地加密成为同类基线；FlowDesk 的默认隐私更强，但缺少让用户主动排除某些应用的控制。
4. **同步的代价被公开承认**：ActivityWatch 用“每设备只写自己的文件夹”回避冲突，Super Productivity 的 op-log 同步 6 周内从 1.83 万行涨到 2.18 万行、修复频繁；对单人维护的 FlowDesk，应先完成本地归档与恢复点，而不是上完整 CRDT。
5. **量化自我产品在“克制”上分化**：目标/上限默认关闭、连续天数允许宽恕、明确“不判断生产力”的产品更容易建立信任；FlowDesk 现有口径（不把计数当专注/评分）应继续保持。
6. **分发质量也是功能**：2026 年本地优先 Tauri/Rust 追踪器密集出现；更新签名、首启引导、多语言、隐藏即释放 WebView 成为标配。FlowDesk 的关闭即销毁 WebView 已领先，但无自动更新、中文单语、无首启引导。

## 3. FlowDesk 4.1.0 基线：优势与真正缺口

| 方面 | 源码确认已有 | 真正缺口 / 技术约束 |
| --- | --- | --- |
| 采集与隐私 | 键盘按 release 计数、按下仅视觉反馈；不记录文本/标题/剪贴板/鼠标移动；手动暂停同时暂停键鼠、网络、前台采样 | 无应用忽略名单；全局暂停无法免打扰地只排除某个应用；无锁屏/会话自动暂停（仅 180s 空闲与 15s 休眠封口）；隐私页只有静态说明 |
| 输入洞察 | 全键盘/F 区/导航/小键盘/鼠标热区、按键排行、1 秒峰值 KPS、趋势/对比、活动会话 | 无应用×单键下钻、单键详情、快捷键组合、长按/多设备口径；无统一时间线 |
| 应用与前台 | 进程 basename、8 个内置分类+自定义/合并、日/小时聚合、空闲 180s、休眠 15s、空闲回溯 | `foreground.sqlite` 只有 `daily_usage`/`hourly_usage` 聚合，没有会话区段表，无法还原“几点在用哪个应用”；旧日期无法补齐 |
| 网络流量 | 每日上下行总量、网卡选择、实时速率、TrafficMonitor `history_traffic.dat` 导入导出、CSV | 无月度配额/阈值/预测提醒；无 Top 天/95th 等统计；无逐应用归因（按设计不抓包） |
| 待办/回顾 | 6 个子页签；`planned_date` 我的今天、最多 3 个重点、预估分钟、5 层子项、拖拽、自然语言新增（仅弹窗内）、保存筛选、归档、五步周回顾、JSON 导入预览与单份快照 | 无任务计时/实际耗时/时间块；重复仅 `daily/weekly/monthly`（已有 `recurrence_anchor_day` 月锚点，按旧截止日推进，非完成日）；无系列 ID/系列编辑/落后策略；周回顾决定不持久化；已保存筛选、「我的今天」重点与手动排序只在 localStorage |
| 会议/提醒 | 系列 + 按次独立内容、日/周/月重复、提前提醒、待办双向关联；到点唤醒调度器；Windows toast 带 `todo_id/meeting_id/meeting_date` | 无 ICS/CalDAV、无参与者/议程、无单次跳过/改期；通知无点击/动作/稍后/直接完成，extra 字段没有消费方 |
| 数据/备份/同步/API | 统计 JSON 备份含键鼠日/应用/峰值/分钟活动/前台时长/可选网络；MongoDB 可选同步（键鼠/应用日统计，可 E2E）；兼容 HTTP/SSE 为独立 CLI 服务 | 统计备份不含待办、会议、分类、偏好、提醒、托盘设置；待办快照只有最近一份且不含会议；会议无快照；`activity/foreground/network/categories/todos/meetings` 都不在 MongoDB 同步内；桌面端不启动 HTTP |
| 桌面/发布 | 8 个主页面 + 7 个设置页签；托盘 4 项菜单、左键/双击可配；置顶悬浮总览 440×620；关闭窗口销毁 WebView；无可见窗口无订阅/动画/轮询 | 无自动更新/签名；无 i18n（界面中文，英文只做装饰性 eyebrow）；无首启引导；无崩溃上报/遥测（有意），日志本地轮转 |

### 3.1 五个技术判断（决定路线图怎么做）

1. **应用排除可以做在事件入口，但只能先做“完全忽略”**。每个键鼠事件在发生时读取 `AppMonitor` 缓存的前台进程（`capture/src/listener/common.rs:21-75`，`capture/src/app_monitor.rs:108-120` 用 `SetWinEventHook` 实时更新），因此可以在计数、分钟活动、前台累计之前统一拦截。但单键计数是全局的，若要做“只计总量、不记单键”的二级排除，需要额外按应用路由单键事件；网络没有应用归因，应用排除不能影响网络。
2. **一日时间线必须先补前台区段存储**。`capture/src/foreground_time/store.rs:6` 明确“存储是按 (date, app) 聚合，不是一会话一行”；`minute_activity` 已有分钟级 per-app 活跃与键鼠计数，可先做活跃时间线，前台精确交替只能从升级后开始记录，旧日期必须显示“仅有聚合数据”。
3. **任务会话不要塞进 `todos.json`**。待办是整文件 JSON 重写（`todo/src/todo/store.rs:145-169`），加入会话会放大写入与损坏面；应新建小型 SQLite 存储，保持 `todos.json` schema v10 不变。空闲段可复用 `minute_activity` 的活跃掩码离线识别，不需要新的轮询定时器。
4. **通知动作在当前插件版本已具备基础**。`Cargo.lock` 已是 `tauri-plugin-notification 2.8.1`；官方 changelog 显示桌面端从 2.6.0 起支持 `onAction` / `Notification::on_action` 与动作按钮。但插件源码注明：Windows 上点击只在 toast 停留屏幕期间回传，进入操作中心后不保证——必须在真实 Win10/11 打包安装态验证并设计降级。
5. **只读 MCP 要先验证 WAL 只读访问**。桌面运行时持有 SQLite WAL 连接；独立的 stdio MCP 进程若直接以只读方式打开，必须证明不会写 WAL/SHM、不阻塞采集、能读到最新数据，且要在单实例/窗口初始化前分流 `--mcp-stdio`。若不成立，就退回到读取用户指定的只读导出/临时快照，绝不复制数据库到云端。

## 4. 路线图

体量标记：`S`（几天级）、`M`（一到两周级）、`L`（两周以上）。这是相对体量，不是日期承诺。

### 4.1 总览

| 编号 | 阶段 | Epic | 类型 | 体量 | 依赖 |
| --- | --- | --- | --- | --- | --- |
| N1 | Now | 隐私采集控制：应用排除与锁屏自动暂停 | 信任底座 | M | 无 |
| N2 | Now | 全量本地归档、恢复点与完整迁移 | 数据底座 | M–L | 无（N3 后扩展模块） |
| N3 | Now | 任务会话计时与“预估 vs 实际” | 日常闭环 | M | N2 归档格式可并行 |
| N4 | Now | 一日时间线与本地日报卡 | 差异化核心 | L | N2 格式；N3 可选叠加 |
| X1 | Next | 通知动作与全局快速捕获 | 日常闭环 | M | 通知插件已具备；N3 可选 |
| X2 | Next | 本地只读 MCP / Agent Skill | 安全开放 | M | N1；WAL 只读验证 |
| X3 | Next | 网络月度配额与阈值提醒 | 快速收益 | S–M | 无（可随时插队） |
| X4 | Next | 可选休息提醒（活动加权 + 抑制栈） | 健康/差异化 | M | 会议数据；X1 通知动作可选 |
| X5 | Next | 待办重复语义升级 | 待办深化 | M–L | 无；与 TODO_ROADMAP 衔接 |
| X6 | Next | 周/月报归档与周回顾打通 | 回顾闭环 | M–L | N4 |
| X7 | Next | 更新分发：检查更新 + 签名清单 | 分发基础 | M | 分发策略决策 |
| X8 | Next | 轻量首启引导 | 首次体验 | S | 无 |

### 4.2 Now：先把底座和每日闭环做扎实

#### N1 隐私采集控制：应用排除与锁屏自动暂停

`Now · M · 建议第一个做`

**为什么**：FlowDesk 的最强卖点是隐私，但现在只有“全暂停”，用户想“永远不统计某个应用/游戏/通讯软件”时只能整体停采；锁屏后也要手动暂停。Snoop v1.2.0、WhatPulse Exclusions、Focusd 白名单都把“忽略名单 + 锁屏暂停”做成了同类基线。它也是后续 MCP/AI 暴露的前提。

**范围**

- **应用忽略名单**：设置 → 隐私新增列表，按前台进程 basename（如 `game.exe`）匹配、大小写不敏感，可从已观察应用中选择或手动添加。命中时在事件入口拦截：不累计按键/点击/滚轮、不更新键鼠热力与单键数据、不写该应用的分钟活动、不累计前台时长，并同步抑制实时按键反馈。规则只影响新数据，不改写历史；从名单移除后恢复采集。
- **统一采集门**：把“用户暂停 / 锁屏自动暂停 / 当前应用被忽略”收敛为采集层单一判定，输入监听与前台采样共用，避免只在 UI 或报表层过滤。网络没有 per-app 归因，应用忽略不影响网络流量，需在设置页与 README 明说。
- **锁屏/会话自动暂停**：在现有 Windows 消息循环/原生窗口（`capture/src/listener/rawinput.rs:133` 已处理 `WM_POWERBROADCAST`）上注册 WTS 会话通知，不使用轮询。锁屏/会话断开进入“自动暂停”，解锁时仅当用户没有手动暂停才恢复；自动与手动暂停分开保存，托盘/悬浮总览显示原因。恢复时沿用现有前台/网络暂停同步与基线重建（`src/runtime/lifecycle.rs:105,408`）。
- **可选小切片**：`暂停 15 分钟 / 1 小时 / 到明早`（一次性到点唤醒，沿用提醒调度方式）；检测到高完整性/管理员前台窗口时只显示“可能漏记”的说明，不自动提权、不注册管理员自启。

**明确不做**：读取窗口标题判断隐私窗口；按网络流量排除应用；鼠标轨迹/位置；管理员 helper。由于不读标题，忽略浏览器等于忽略整个浏览器进程，无法只忽略隐私窗口——这是隐私设计的可接受代价，但要写清楚。

**验收**

- 隔离实例测试证明：忽略应用在前台时输入、分钟活动、前台时长都不新增；切回普通应用后恢复；历史数据不变；与手动暂停、锁屏自动暂停的组合状态正确；应用切换无归因延迟。
- 无新增轮询线程；无可见窗口时不创建 WebView；不修改 ACL、不自动提权；忽略名单持久化并进入 N2 归档。
- 隐私设置页与 README 的采集口径同步更新；`frontend/PrivacySettings.test` 类覆盖关键文案/状态。

**证据**：Snoop v1.2.0（忽略名单、Windows/macOS 锁屏与屏保暂停、管理员窗口漏记提示）；WhatPulse Exclusions 的两级排除（非 GitHub 官方帮助 + `client-translations` 字符串；N1 只做其中更简单的“完全忽略”一级）；Focusd 白名单/暂停；FlowDesk `capture/src/listener/common.rs:21-75`、`capture/src/app_monitor.rs:108-120`、`capture/src/foreground_time.rs:74-76`、`frontend/PrivacySettings.tsx`。

#### N2 全量本地归档、恢复点与完整迁移

`Now · M–L · 可与 N1 并行启动`

**为什么**：目前“键鼠统计 JSON 备份”不包含待办、会议、分类、偏好、提醒与托盘设置；待办只有最近一份快照，会议没有；MongoDB 只同步键鼠/应用日统计。重装、换机或误操作可能永久丢失待办/会议内容。竞品已经把备份升级为“可往返归档 + 恢复点 + 脱敏导出”：Vikunja 的导出 zip 可被自己的迁移器再导入，Super Productivity 在覆盖/导入前留 3 个恢复点并另有 privacy-export，ActivityWatch 支持区间导出与去重导入。

**范围**

- **单文件完整归档**（工作名 `.flowdesk-archive.zip`）：`manifest.json` 记录格式版本、应用版本、生成时间、各模块 schema 版本、文件清单与 SHA-256、`secrets_included=false`。覆盖：
  - 统计：monitor 日/键/应用/峰值、activity 分钟活动（含 gzip 归档）、network 日流量、foreground.sqlite（前台日/小时 + 应用分类）——通过现有存储的事务/快照能力导出一致性数据，不直接拷贝正在写入的文件；
  - 内容：`todos.json`、`meetings.json`、`reminders.json`、`tray-settings.json`、悬浮窗位置/相关设置、白名单内的非敏感偏好。
- **不打包**：`config.json` 中的 API token、MongoDB 地址/口令/同步加密口令、device_id、同步日志等机密。当前只存在 WebView `localStorage` 的已保存筛选、“我的今天”排序/重点不在后端数据里，MVP 在 UI 明确不随归档迁移；后续可考虑迁移到数据目录。
- **恢复**：先预览（应用/schema 版本、日期范围、各模块条数、未知/缺失模块）；拒绝比当前程序更新的 schema；恢复时进入维护态：暂停采集 → flush → 自动生成恢复点 → 逐模块校验并原子写入 → 重新加载或提示重启。绝不在运行中直接覆盖已打开的 SQLite/JSON；跨库不是原子事务，失败需逐模块报告并保留恢复点。
- **恢复点**：在完整恢复、统计覆盖导入、待办导入、清空已完成/归档、同步目标切换前自动生成，保留最近 3 份；设置页统一列出时间/范围/大小/恢复入口。兼容现有 `todos.json.import-snapshot`（迁移或并列展示，不丢失旧快照）。
- **Slice B（可后置）**：脱敏诊断导出——仅白名单字段（版本、schema、计数、错误码），不含应用名、路径、待办/会议文本、主机信息与 token，用于反馈问题/提 issue。

**明确不做**：云上传/自动同步；导出密钥或连接串；SQLCipher 全库迁移；加密归档（放 Later，先定威胁模型）。

**验收**

- 临时数据目录往返：导出→恢复后各模块条数与关键值一致；重复恢复幂等；旧 schema 可升级、新 schema 被拒绝且原数据不变；截断/校验失败/缺文件失败关闭并给出可理解的错误。
- 对归档做秘密扫描断言：无 token、同步口令、Mongo 连接串、device_id；README/UI 明示归档含待办标题与会议内容，应妥善保管。
- 每个破坏性操作都会先产生恢复点；恢复到错误归档后可撤销；现有统计 JSON 备份/导入与待办快照仍可用。

**证据**：Vikunja 版本化可再导入 zip；Super Productivity 恢复点/自动备份与 privacy-export；ActivityWatch 导出区间/导入去重；Snoop 导入前备份与幂等合并；FlowDesk `README.md:114,365`、`todo/src/todo/store.rs:145-169`、`src/runtime/backup.rs`、`src/runtime/import.rs`、`src/runtime/startup.rs:70-71`。

#### N3 任务会话计时与“预估 vs 实际”

`Now · M · 可与 N1 并行；独立存储不改 todos.json`

**为什么**：待办已有 `duration_minutes` 预估、“我的今天”和五步周回顾，却没有实际投入；用户无法回答“估了 45 分钟，实际花了多久”。Super Productivity 把任务计时、闲置确认和每日反思连在一起；Vikunja 的时间跟踪是 Pro 能力——本地免费的任务会话计时正是 FlowDesk 可差异化的缺口，也是 `TODO_ROADMAP.md` Stage D 的延续。

**范围**

- **会话存储**：新增小型 SQLite（工作名 `sessions.sqlite`，放 `db/`），记录任务 ID、开始/结束时间、状态、已确认秒数、待确认空闲段、来源（计时/手动补记）、更新时间与备注；同一时刻仅一个活动会话；崩溃/重启后保留未结束会话，下次打开时询问继续/结束并手工校正结束时间，不静默计入关机时段。
- **入口与修正**：待办详情与“我的今天”行内开始/暂停/继续/结束；支持手动补记、修改、删除；开始另一个任务时提示结束当前会话或切换；托盘模式不创建常驻窗口、不用轮询定时器。
- **空闲确认**：复用现有 `minute_activity` 的活跃秒/`active_mask` 离线识别会话内的长空闲段（阈值可设，默认 5 分钟），标记为“待确认空闲”；下次打开主窗或结束会话时由用户选择“计入任务 / 归为休息 / 扣除”。未处理前单列展示且不计入“已确认实际”，不自动扣时间。
- **回顾与口径**：任务详情/我的今天显示“预估 vs 已确认实际”；五步周回顾的负载步骤使用已确认实际（没有会话时仍用预估）；输入活跃秒只作为独立观察项，明确标注“输入活跃 ≠ 任务时长/专注”，不相加、不生成评分、不自动开始会话。

**明确不做**：番茄钟/Flowtime/强制专注模式、自动把键鼠活跃归因为工作时间、后台计时轮询或隐藏 WebView 弹窗。

**验收**

- 会话 CRUD、单活动会话、并发开始切换、崩溃恢复、跨天、睡眠、暂停、忽略应用、系统时间回拨的测试；手动会话时间与输入活跃时间分栏显示。
- `todos.json` schema 保持 v10；周回顾读取新值；会话表纳入 N2 归档且旧归档可兼容导入。
- 无可见窗口时无新增 WebView、无轮询；空闲识别基于已有分钟数据，不增加采集负担。

**证据**：Super Productivity 闲置确认对话框（不自动扣时间）、专注策略与“结束一天”评估/反思；Vikunja 时间跟踪 Pro 门控；`TODO_ROADMAP.md` Stage D；FlowDesk `todo/src/todo.rs`（预估字段）、`activity/src/analytics/store.rs`（`minute_activity`/`active_mask`）、`frontend/myDay.ts`、`frontend/weeklyReview.ts`。

#### N4 一日时间线与本地日报卡

`Now · L（分两片） · 差异化核心 · 依赖 N2 格式`

**为什么**：FlowDesk 是少数同时拥有键鼠、前台、网络、待办、会议数据的本地产品，但这些数据分散在多个页面：活动会话页只有最近输入会话的点状列表，前台页只有聚合/排行，无法回答“今天下午我在忙什么、哪段时间在开会、完成了什么”。2026 年同类产品的主战场正是可下钻时间线 + 日/周报告（Snoop 按应用分行的输入强度时间线、Backglance 24h 堆叠、Katsudo 日收据、ActivityWatch 时间线）。

**范围 — 切片 A：一日时间线（可先交付）**

- 新增“一日时间线”视图（或总览内的独立页面）：选择日期，展示 24 小时时间带；每个应用一条泳道，活跃输入强度来自现有 `minute_activity` 的 keys/clicks/scrolls/`active_mask`；前台时长先用现有小时聚合展示并标注“小时粒度”，不假装分钟精度；点击应用/时段跳转到应用洞察或对应日期。
- 在时间带上叠加：会议 occurrence（有开始时间/时长）、待办计划/完成标记（按 `planned_date`/到期时间/完成时间可定位的部分）、N3 任务会话（若已上线）、网络日总量摘要卡（只有日总量，不伪造时间位置）。
- 对升级前的日期，只展示已有聚合与活跃分钟，并显著标注“仅聚合数据，无前台区段”；不反推历史。

**范围 — 切片 B：前台区段持久化（新数据才有）**

- 在 `foreground.sqlite` 增加紧凑区段表：按应用切换、空闲 180 秒、休眠 15 秒、跨天切开/合并相邻区段；忽略应用与暂停期间不写入；提供可配置保留/聚合策略，控制长期体积。
- 时间线改用精确前台区段，并始终区分三个口径：**前台（含无操作）**、**输入活跃**、**任务会话（用户声明）**；图例与页面说明写清楚，不合成单一“生产力”数字。

**范围 — 本地日报卡**

- 确定性本地中文模板（无 AI、无网络）：输入总量、输入活跃时长、前台/应用 Top N 与分类、网络上下行、待办完成/计划、会议数量、与近 7 日均值及上周同日的对比；数据不足时显示“数据不足”，不输出空洞报告。
- 支持复制 Markdown/文本与导出 1080px PNG；导出前逐项可隐藏（尤其应用名/分类），提供“隐藏应用名称”快捷开关；不包含窗口标题（本来就没有）或路径。

**明确不做**：周/月报归档与年度手账（放 Next/Later）；截图/标题/URL/域名采集；把前台时长或输入活跃包装成生产力评分。

**验收**

- 聚合/分段/跨天/休眠/暂停/忽略应用测试；升级前后日期行为符合说明；一年范围的渲染与查询性能可接受；切换日期/关闭页面不保留后台任务；PNG 隐藏项确实不渲染；空数据日、暂停日、忽略应用日正确。
- 口径文案经检查并写入 README；页面不发起新网络请求；时间线数据随 N2 归档迁移。

**证据**：Snoop 按应用分行的输入强度时间线与自动日/周/月报；Backglance 24h 分时段堆叠日视图；Katsudo 日收据/周账单（`src/views/Receipt.tsx`）；Patina/AW 的 idle 与前台口径；FlowDesk `capture/src/foreground_time/store.rs:6`、`activity/src/analytics/store.rs`、`frontend/SessionsPage.tsx`、`frontend/ForegroundPage.tsx`。

### 4.3 Next：闭环、开放与分发

以下按依赖与价值排序，不代表全部同时开工。

#### X1 通知动作与全局快速捕获

`Next · M`

- **通知闭环**：用现有 `tauri-plugin-notification 2.8.1`（桌面 action 回调自 2.6.0 起）为待办/会议提醒增加动作：**完成**、**稍后 10 分钟 / 1 小时 / 明早**、**打开**。Rust 侧注册 action handler：完成直接更新待办；稍后写入 snooze 状态并交给现有到点调度器（一次性唤醒，不轮询）；打开才创建/显示主窗并定位待办/会议；现有 `reminders.rs` 的 `todo_id/meeting_id/meeting_date` extra 可作为关联数据。
- **Windows 限制**：插件文档注明 toast 点击只在通知停留屏幕期间回传，进入操作中心后不保证；必须在真实 Win10/11 打包态验证动作按钮显示与回传，并保留“托盘/主窗打开”的降级路径，不把点击当作唯一入口。
- **全局快速捕获**：用 `tauri-plugin-global-shortcut 2.4.1` 注册可配置全局热键（必须含修饰键，冲突/注册失败明确提示），呼出小型捕获窗（居中/靠近光标，Esc/失焦关闭后销毁 WebView，保持托盘模式零 WebView）；托盘菜单增加“快速添加待办”。默认把标题按字面量保存为顶层无日期待办（进入现有周回顾收件箱语义），不自动解析自然语言；展开后再显示计划/截止/优先级等字段；校验沿用现有上限与字符计数。
- **可选后续**：`flowdesk://add-todo?title=...` URL 协议（HKCU 注册、冷启动排队、标题按字面量、歧义即失败）。

**验收**：action 事件模拟测试完成/稍后/打开三条路径；无窗口时完成与稍后不创建 WebView；snooze 持久化且重启后仍生效；热键冲突提示；捕获窗关闭销毁 WebView；单实例、`--tray` 自启与未来 `--mcp-stdio` 参数互不干扰；记录真机验证结果。

**证据**：Tasks.org 通知动作（Android 参照，含稍后/完成/编辑）；Vikunja Electron 全局快捷录入（默认 `Ctrl+Shift+A`、强修饰键校验）；Super Productivity URL Scheme；Tauri plugins notification 2.8.1/global-shortcut 2.4.1；FlowDesk `src-tauri/src/reminders.rs:101-140`、`todo/src/todo_reminder/*`、`src-tauri/src/tray.rs`、`frontend/TodoCreateDialog.tsx`。

#### X2 本地只读 MCP / Agent Skill

`Next · M · 先做 WAL 只读设计验证`

- **形态**：独立的 stdio MCP 入口（如 `flowdesk-mcp`，或 `flowdesk-desktop --mcp-stdio` 在单实例/窗口/托盘/通知初始化之前分流）；调用时读取数据、退出即结束；**不监听端口、不创建 WebView、不常驻、不联网**。
- **只读工具（全部 `readOnlyHint`，无写入/改期/自动排程）**：
  - `get_day_summary(date)`：输入总量/活跃、应用 Top N 与分类、前台、网络、待办/会议计数；
  - `get_range_summary(start, end)`：与上一等长周期对比、覆盖与未知秒；
  - `get_timeline_summary(date)`：应用/时段聚合，不返回窗口标题（FlowDesk 本来也没有）；
  - `get_todo_review_context`：周回顾所需的完成/逾期/计划/未动统计；待办标题默认不返回，若开放必须单独 scope/开关并明确告知内容会交给模型；
  - `get_data_inventory`：可用日期、schema、暂停/忽略/归档导致的缺口。
- **隐私与质量**：复用 N1 的采集结果（数据本身不存在）；不返回原始数据库、逐键明细、路径、token、配置、网卡硬件信息；限制时间范围与响应大小；数据稀疏/陈旧/降级时返回 `unknown_seconds`/`no_data`（fail-closed），不能把 0 当结论；README/设置页明确“FlowDesk 自身不联网，但 MCP 客户端可能把工具结果发给模型提供方”，逐工具列出返回字段。
- **Skill**：随包提供 `SKILL.md` 与客户端配置示例，包含“今日简报 / 本周回顾 / 对比上周”提示词模板；只给只读工具，不自动改数据。聚合复用现有 Rust 报表/查询口径，不开自由 SQL/AQL。

**设计验证（开工前）**：在隔离数据目录测试桌面运行并持有 WAL 连接时，只读打开能否不写、不锁、不新建 WAL/SHM、读到最新数据；失败则降级为读取用户指定的只读导出或临时快照（源库仍不得被修改）。同时验证 `todos.json` 原子替换窗口下的读取重试。

**验收**：工具输出的黄金测试；调用前后源 DB/WAL/SHM 哈希与 mtime 不变；桌面运行/关闭两种状态可用；无监听端口、WebView、轮询；schema 过新/损坏时失败关闭；被忽略应用不出现；范围与响应上限测试；不提供写工具。

**证据**：`ActivityWatch/aw-mcp`（fail-closed 行为摘要、readOnlyHint、明确隐私披露；但未发布且多数工具仍返回窗口事件/标题——不照搬）；Super Productivity 本地 MCP 的作用域、一次性 key、响应上限与拒绝 Origin；Vikunja 白名单与 MCP Skills（v2.9.x）；WhatPulse 只读 SQLite Skill（整库开放是反例）；FlowDesk `src/api/guard.rs`、`src/api/queries.rs`、`src/runtime/report.rs`。

#### X3 网络月度配额与阈值提醒

`Next · S–M · 快速收益，可随时插队`

- 网络流量页/设置增加月度预算（GB/TB）与计费周期起始日（1–28，或明确 29–31 的月末钳制规则）；按周期累计 up+down（可选分别/合计），设 80% / 100% 阈值，可选按近 7 日或当前速率预测本月超限。
- 只在现有网络采样落盘/更新事件上评估阈值，无需新定时器；持久化“本周期已触发阈值”，跨周期、重置、时间回拨行为可测；通知复用现有 AUMID/toast 与提醒开关；托盘/悬浮总览显示预算进度，页面显示剩余/预测。
- 不做逐应用归因、抓包/Npcap、管理员权限。

**验收**：每个阈值每周期只触发一次、跨月重置、回拨、无数据/稀疏数据、关闭预算的状态机测试；不新增线程；离线或被暂停时不误报。

**证据**：vnstat `--alert`（hour/day/month/year、estimate、quota 用途、`MonthRotate`）；ntopng Traffic Rules（周期 + Active Hours，但属企业版）；TrafficMonitor 今日流量越线提醒；FlowDesk `capture/src/network_monitor/store.rs`、`src-tauri/src/reminders.rs:101-140`、`frontend/NetworkPage.tsx`。

#### X4 可选休息提醒（活动加权 + 抑制栈 + 渐进提醒）

`Next · M · 默认关闭`

- 设置中显式开启；预设如 50 分钟工作 / 5 分钟微休息或自定义。计时以 FlowDesk 已有输入活跃信号加权：空闲达到阈值视为自然休息并重置；到点用一次性唤醒/事件驱动，不做持续轮询。
- 提醒默认不抢焦点：轻提示/通知卡片提供“现在休息 / 稍后 5、10、15 分钟 / 本次跳过”；只有用户选择休息才进入倒计时；不锁键鼠、不强制全屏、不遮挡会议。
- 抑制原因栈：会议进行中（直接读 FlowDesk 会议 occurrence）、任务会话进行中（可选）、全屏/勿扰（到点懒检查，不后台轮询）、手动暂停、锁屏/休眠；任一原因消失后恢复；长挂起设上限（如 60 分钟）并提前提示，不能静默冻结。不读取麦克风/摄像头占用。
- 不输出连续天数、合规率或“生产力评分”；最多保留本地的今日休息次数。

**验收**：假时钟测试覆盖活跃累计、空闲重置、稍后/跳过、会议/全屏/锁屏/手动暂停的抑制与上限；托盘模式无 WebView；默认关闭且选项说明清楚；通知动作复用 X1 或轻量菜单。

**证据**：Workrave（活动三计时器 + 空闲重置 + 每日上限）；OpenCareEyes（渐进不抢焦点卡片、60 秒升级、Esc 可撤销延后）；Yonder（抑制原因栈、60 分钟上限、打字等待）；Stretchly（DND/锁屏暂停及其“Not Reliable”说明）；FlowDesk 会议/提醒/活跃数据（`frontend/meetings/*`、`todo/src/todo_reminder/*`、`activity/src/analytics/store.rs`）。

#### X5 待办重复语义升级

`Next · M–L`

- 在现有 `daily/weekly/monthly` + `recurrence_anchor_day`（v4.1.0 已支持月锚点日回弹，旧路线图中“28 日钳制”的说法已过时）基础上补齐：按完成日重复（完成后 N 天/周/月）、落后策略（保留全部 / 只保留最新 / 等完成再做）、结束条件（永不 / 到某日 / 共 N 次）、每周多选星期、月度“第 N 个周几 / 最后一天”、暂停系列、未来 3 次日期预览。
- 引入稳定系列/实例身份与幂等键：重开再完成不能重复生成下一期；迟完成不一次生成多个已逾期实例；支持有限范围的“仅本次 / 本次及以后”编辑。
- 与会议共用规则模型、预览文案和测试向量，为未来 ICS 往返铺路；保持现有容量上限与 schema 迁移兼容；导入/导出/快照/归档覆盖新字段。

**验收**：闰年、月末/最后一天、本地日界与 DST、结束条件、重开重复、迟完成、导入旧文件的黄金用例；前端预览与后端生成一致；周回顾/我的今天/日历正确显示下一期。

**证据**：Super Productivity（完成后重复、落后三选一、月锚点/最后一天、暂停全部、未来预览）；Tasks.org（RRULE 引擎与两种基准）；Nextcloud Calendar（结束条件、单次例外）；Vikunja `repeat_mode`；FlowDesk `todo/src/todo/recurrence.rs`（基线 Q1）与 `TODO_ROADMAP.md`。

#### X6 周/月报归档与周回顾打通

`Next · M–L · 依赖 N4`

- 在日报卡基础上生成周报/月报快照：打开时按需生成、不后台计算；设最低数据门槛（如周 ≥3 个活跃日、月 ≥10 个活跃日），不足时不出报告或只出短笺；已生成快照冻结当时的应用分类/名称与统计口径，可手动重生成但保留旧快照；进行中的周/月只与已结束的等长日期比较。
- 把现有五步周回顾的“决定”（目标待办、改期/放弃/保留、下周重点）持久化到新的本地存储（新 SQLite 或独立 JSON，不塞进 `todos.json`），在周报页与数据并排展示、可导出 Markdown；不自动改写待办。
- 打印友好视图与文本导出；年度手账、PNG 分享卡留到 Later 的年度回顾。

**验收**：快照生成/冻结/重生成、进行中周期比较、门槛、周回顾决定持久化/导出；不启用后台任务；数据不足与跨时区边界有测试。

**证据**：Snoop 自动报告门槛（周报 ≥3 活跃日、月报 ≥10 活跃日）、分类快照冻结与年度手账封存；Katsudo 日收据、周账单与年度回顾；Vikunja weekly-review Skill；FlowDesk `frontend/TodoReviewDialog.tsx`、`frontend/useWeeklyReviewDialog.ts`（当前决定不持久化）、`activity`/`foreground` 聚合。

#### X7 更新分发：检查更新 + 签名清单

`Next · M · 需先确认分发策略`

- **阶段一**：设置/托盘提供“检查更新”，读取 GitHub Release 的版本与说明，由用户确认下载安装包并校验发布 `sha256sums.txt`；离线/失败静默，不弹错误轰炸；不自动提权。
- **阶段二**：接入 `tauri-plugin-updater` 2.14.x（minisign 验签、NSIS 安装模式、`require_signed_version=true`、`allow_downgrades=false`），或按更新清单签名（先验签再解析、包下载后 staged 复验、显式安装）。默认关闭或每日最多检查一次；安装前暂停采集并 flush，保留数据；支持 `--tray`/自启参数；验证现有 NSIS 安装模式，避免依赖管理员权限。
- **签名边界**：更新包签名用于防篡改/防降级，不等于 Windows Authenticode 代码签名；后者仍影响 SmartScreen，是否购买证书是成本/身份决策，单独拍板。

**验收**：验签失败、版本不匹配、包过大、降级包均被拒绝；模拟升级后数据与设置不丢；安装失败保留旧版本；无网络时静默；Release 流程能生成并签名清单；文档如实说明 SmartScreen 现状。

**证据**：Snoop（`latest.json` + `.sig`、先验签再解析、pending 二次验签、NSIS ` /UPDATE`）；Katsudo（minisign 版本绑定、200MB 上限、staged 复验、显式安装、未做 Authenticode 的说明）；ClickPulse 清单/SHA256；Tauri plugins updater 2.14.1；FlowDesk `.github/workflows/release.yml`、`src-tauri/tauri.conf.json`。

#### X8 轻量首启引导

`Next · S`

- 仅手动首次启动（`--tray`/自启不弹）显示 3–4 步可跳过引导：第一步说明本地隐私边界、暂停/忽略入口、统计口径（release 计数、不存文本/标题）；第二步选择托盘左键行为与开机自启；第三步指向今天/待办/时间线入口。设置页可重放。
- 不驻留 WebView、不引入常驻动画、不做营销/社群邀请。

**验收**：只显示一次（本地记录）、自启不显示、跳过/重放、键盘可操作与焦点管理、不触发采集逻辑变化。

**证据**：Snoop 4 步 spotlight 导览（首屏隐私说明、可重放）；Xi 首启选择显示形态（仅手动启动弹、自启静默）；FlowDesk `src-tauri/src/tray.rs`、`src-tauri/src/init.rs`、`frontend/SettingsPage.tsx`。

### 4.4 Later / 观察项

| 项目 | 启动条件 | 说明 |
| --- | --- | --- |
| 年度手账 / 个人最佳 / 里程碑 | N4+N6 报告体系稳定，且 Q4 前有明确需求 | 借 Snoop 封存制、Katsudo 任意年份/逐项隐藏/1080px PNG、WhatPulse Wrapped；不做云分享、联赛、不可宽恕 streak；一律非评分口径 |
| ICS 导入/导出与只读订阅 | 用户明确提出日历互通 | 先做 `.ics` 文件（会议 VEVENT、待办 VTODO），映射 FlowDesk 的日/周/月规则；CalDAV 双向仅在确有需求时评估，不做 CalDAV 服务器 |
| 会议轻量提案与单次改期/跳过 | 会议使用频率上升且有协调痛点 | 借 Nextcloud Proposal 的候选时间/暂定占位/转正，改为本地手动记录回复，不做公网链接与邮件 |
| 键鼠下钻：应用×单键、单键详情、快捷键组合、长按、多设备/扩展键 | N4 口径稳定后，且输入洞察仍有高优反馈 | 借 Snoop/Katsudo/ClickPulse；需要改键鼠数据模型，优先级低于“每日闭环”；不引入鼠标轨迹/位置 |
| 英文/多语界面 | 确认海外用户是目标市场 | Snoop/Katsudo/Xi/TrafficMonitor 均支持多语言；这是横切大改造，若立项应提前到 Next，覆盖托盘/通知/更新/错误 |
| 本地加密 / 应用锁 / 加密归档 | 明确威胁模型（共享电脑/设备丢失）后 | 先把加密归档作为低风险选项；不要盲目把现有库迁到 SQLCipher（兼容与 WAL/迁移风险高） |
| 同步范围扩展（待办/会议/统计） | N2 归档与恢复点上线后 | 先做实体 revision + 墓碑或按设备追加日志；不做完整 op-log/CRDT；保留现有 MongoDB 可选同步 |
| 逐应用网络流量 | 先做无抓包/无管理员的 ETW/WFP 可行性验证 | 若无法兼顾隐私与稳定性，明确维持“只记日总量”；不引入 Npcap/管理员/psutil 估算 |
| 应用/分类每日限额 | X4 休息层稳定后 | 默认关闭、只提示、避让会议/全屏；不做按键量目标/评分 |
| 托盘 popover / 贴边形态 / 点击穿透 | 有明确用户反馈 | 保留托盘作为兜底；不注入 Explorer/任务栏、不做 DLL 插件；优先动效与可访问性 |
| 本地提示词包（复制给 AI） | MCP 太重或用户主要用网页 AI | 借 ClickPulse 的本地生成提示词思路，由用户手动复制；FlowDesk 不代发 |

### 4.5 明确非目标

1. **账号、云同步、团队、公开资料、排行榜、联赛、好友、多人竞速**——与本地优先、单人维护冲突，也不服务于“个人一天的闭环”。
2. **网站/URL、窗口标题、剪贴板、输入文本、截图/OCR、鼠标轨迹**——直接破坏 FlowDesk 最强的隐私承诺；即使做成可选也不做。
3. **生产力评分、专注评分、合规率、按键量目标**——FlowDesk 已明确不把计数/活跃秒当生产力；只做观察值与自我对比。
4. **内置云 AI、自动排程/自动改期、默认外发数据**——AI 只通过用户显式启用的只读 MCP/Skill 接入；FlowDesk 自身不联网、不存 API key。
5. **抓包/Npcap、管理员权限、自动提权、管理员自启 helper**——不符合权限/隐私约束；高完整性窗口只提示漏记风险。
6. **任务栏注入、系统级插件市场/DLL 插件、浏览器扩展**——维护成本与安全面大；Tauri 插件为编译期静态链接，不引入运行时原生插件。
7. **重型项目管理**（项目/甘特/看板/CRM/预约页/团队日历服务器/ASR 会议转写）——待办保持个人、轻量、本地。
8. **完整多设备同步/op-log/CRDT、移动端、macOS/Linux 支持**——先把 Windows 本地体验、归档与恢复做透。

## 5. 验证方式与衡量

不做远程遥测/崩溃上报；不用使用数据换取路线图依据。验证以自动化测试、隔离实例命令行验证和自用/反馈为主：

- **硬不变量**（每个 epic 合并前都跑）：托盘/无可见窗口时不保留 WebView、UI 订阅、轮询定时器或动画；键盘总数按 release，视觉反馈按 press；不采集/不持久化输入文本、窗口标题、剪贴板、鼠标轨迹、URL/IP；不自动提权、不改目录 ACL、保留既有 DB/WAL/SHM 与无关改动；schema 版本/文档锚点同步更新；`CHANGELOG.md` 与代码同提交。
- **可测的出口标准**：N1 的忽略/锁屏状态机与零漏记测试；N2 的归档往返与秘密扫描；N3 的崩溃/空闲确认；N4 的分段准确度与旧数据标注；X1 的 action 回传；X2 的源库零写入（哈希/mtime）；X3 的阈值去重；X7 的验签/防降级测试。各 epic 的“验收”即出口标准。
- **性能/资源**：打开页面才计算时间线/报告；对一年数据和长会话做基准；对比托盘/悬浮模式现有 CPU/内存基线，避免为功能引入常驻工作。
- **用户验证**：用隔离数据目录自用 1–2 周；收集 GitHub issue/反馈；如以后需要本地使用统计，只留在本机且默认关闭，不上传。

## 6. 需要拍板的问题

1. **Now 的取舍**：是否按 `N1 → N2 → N3 → N4` 推进？如果只能先做两个，建议 `N1 + N3`（先隐私控制与任务计时）；`N4` 是可见性最高的差异化，但依赖前台区段持久化与较长实现周期。
2. **分发与语言**：自动更新/更新签名是否进入下一个版本？是否计划购买 Authenticode 证书？英文界面是否瞄准海外用户——如果是，i18n 和首启引导应提前到 Next，因为 i18n 会横切所有页面与托盘/通知文案。
3. **本地 MCP/Skill 是否立项**：只做只读聚合（推荐），还是愿意单独开放“待办标题”scope，甚至未来写工具？“FlowDesk 内置 AI 面板/云模型”是否需要明确列为非目标？
4. **应用排除的语义**：是否可以只做“完全忽略应用”（推荐，符合现有事件归因与隐私口径），而不做 WhatPulse 式“只计总量不记单键”？同时确认“忽略浏览器 = 整个浏览器进程，网络不受影响”可以接受。
5. **本地加密**：当前的“数据目录 DACL + 不采内容”是否足够，还是需要加密归档/应用锁？如果要做，先把威胁模型（共享账户、设备丢失、云盘备份）写清楚。
6. **归档是否加密**：N2 的完整归档会包含待办标题与会议内容；MVP 明文保存并提示是否可接受，还是要在 N2 内直接加入口令加密（复用现有 AES-256-GCM/PBKDF2）？

## 7. 与 TODO_ROADMAP.md 的关系

`TODO_ROADMAP.md` 写于 2026-12-14、基线 v3.5.3，仍是待办模块的详细设计参考（清单/项目、重复、计时、提醒、ICS 等）。其中已在 v4.1.0 落地的部分（`planned_date`/我的今天、日历拖拽、自然语言新增、保存筛选、周回顾、多层子项、归档、会议与提醒等）不应再当成待办；本文件负责跨模块优先级，X5/N3 分别承接其重复语义与执行计时部分。后续实现 X5 时建议同步更新 `TODO_ROADMAP.md` 的状态，避免两份文档口径漂移。

## 附录 A：核心竞品快照（2027-01-01 GitHub API）

> ★ 为快照值；闭源/非 GitHub 来源在备注中注明。小型新仓库更新极快，引用前请复查版本。

| 项目 | ★ | 许可 | 平台 / 状态与注意点 |
| --- | ---: | --- | --- |
| [WhatPulse](https://whatpulse.org)（[官方 AI Skill](https://github.com/whatpulse/whatpulse-ai-agent-skill)、[browser-extension](https://github.com/whatpulse/browser-extension)） | 0–1 | 客户端闭源；Skill README 标 MIT，扩展 BSL-1.1/未识别 | Windows/macOS/Linux 桌面 + 云账户；官方帮助/博客为闭源功能依据（非 GitHub 源码）；整库 SQL 开放是反例 |
| [Nerakolox/Snoop](https://github.com/Nerakolox/Snoop) | 35 | MIT | Windows/macOS（Tauri 2 + Rust）；v1.2.0（2026-12-29）；SQLCipher、忽略名单、锁屏暂停、本机 MCP（默认关闭、回环只读） |
| [invictus-1/Katsudo](https://github.com/invictus-1/Katsudo) | 3 | GPL-3.0-only + 附加条款 | Windows（Tauri 2）；v1.12.1（2026-12-30）；日收据、年度回顾、目标限额、minisign 更新；小社区/高速迭代 |
| [NyyCui/Xi](https://github.com/NyyCui/Xi) | 1 | GPL-3.0 | Windows；v1.5.0（2026-12-27）；贴边形态、首启选择、锁屏暂停；非常新 |
| [endNone/ClickPulse](https://github.com/endNone/ClickPulse) | 48 | GPL-3.0-or-later（另有商标附加条款） | Windows/macOS/Linux（Rust 原生壳，非 Tauri）；报告卡、快捷键统计、WebView 延迟释放；Windows 包未签名 |
| [zxc7563598/key-heat](https://github.com/zxc7563598/key-heat) | 14 | MIT | Windows/macOS（Go + Wails 3 + Vue 3）；极简按天按键计数、年度贡献热力、本地提示词；功能较浅 |
| [ActivityWatch](https://github.com/ActivityWatch/activitywatch) | 20,318 | MPL-2.0 | Windows/macOS/Linux/Android；本地时间追踪平台；`aw-tauri` 73★ 为实验性，`aw-mcp` 1★ 为首版候选（未发布） |
| [ActivityWatch/aw-mcp](https://github.com/ActivityWatch/aw-mcp) | 1 | MIT | Python stdio MCP；行为摘要 fail-closed；5 个工具中 3 个仍返回窗口事件/标题；未发布 PyPI，WIP |
| [ActivityWatch/aw-watcher-input](https://github.com/ActivityWatch/aw-watcher-input) | 174 | GitHub API 未识别（pyproject 标 MPL-2.0） | ActivityWatch 的输入计数 watcher；5 秒心跳合并、无键位/热力；仅作口径对照 |
| [ActivityWatch/aw-watcher-checkin](https://github.com/ActivityWatch/aw-watcher-checkin) | 2 | MIT | 已归档，README 指向后续实验；不作为已交付参考 |
| [Tomotsugu-dev/Backglance](https://github.com/Tomotsugu-dev/Backglance) | 336 | GPL-3.0 | Windows/macOS/Linux（Tauri 2 + Rust + React 19）；24h 日视图、本地模板/AI 报告；含截图/OCR（默认关闭），不学其采集面 |
| [Ceceliaee/patina](https://github.com/Ceceliaee/patina) | 685 | MIT | Windows（Rust + GPUI）；前台会话时间线、锁屏/空闲/媒体持续参与、Wasm 插件；参考其口径与限制 |
| [Mystic-Stars/echo](https://github.com/Mystic-Stars/echo) | 265 | GPL-3.0 | Windows（Rust + Slint）；时间色带、周/月/年度回顾、健康提醒；较新 |
| [0xarchit/Focusd](https://github.com/0xarchit/Focusd) | 51 | MIT | Windows CLI/TUI 守护进程；白名单、锁屏/会话处理、应用限额；无原生托盘 GUI |
| [zhongyang219/TrafficMonitor](https://github.com/zhongyang219/TrafficMonitor) | 47,546 | Anti-996（非 OSI） | Windows C++/MFC；悬浮窗、任务栏嵌入、阈值提醒、DLL 插件；许可与插件维护成本需注意 |
| [GyulyVGC/sniffnet](https://github.com/GyulyVGC/sniffnet) | 44,532 | Apache-2.0 / MIT | 跨平台 Rust 抓包分析；逐应用带宽、Webhook；Windows 需 Npcap/权限，与 FlowDesk 边界不同 |
| [ntop/ntopng](https://github.com/ntop/ntopng) | 8,445 | GPL-3.0 | Linux/Docker 等 Web 流量分析；Traffic Rules 属 Enterprise M；仅作阈值模型参考 |
| [vergoh/vnstat](https://github.com/vergoh/vnstat) | 1,831 | GPL-2.0 | Linux/BSD 守护进程 + CLI；`--alert`/估算/`MonthRotate` 是最清晰的配额模型参考；非 Windows |
| [super-productivity/super-productivity](https://github.com/super-productivity/super-productivity) | 25,088 | MIT | Electron + Angular（Win/macOS/Linux/Android/iOS/Web）；任务计时/闲置确认/结束一天/本地 MCP/恢复点；重单体 |
| [go-vikunja/vikunja](https://github.com/go-vikunja/vikunja) | 6,526 | AGPL-3.0 | Go 服务端 + Electron 桌面壳；MCP（v2.7.0）、Skills（v2.9.x）、可再导入 zip；时间跟踪为 Pro 门控 |
| [tasks/tasks](https://github.com/tasks/tasks) | 5,930 | GPL-3.0 | Android 主形态 + Compose Desktop alpha + iOS；RRULE、通知动作；桌面不可视为成熟 |
| [nextcloud/calendar](https://github.com/nextcloud/calendar) | 1,215 | AGPL-3.0 | Nextcloud 应用（Vue + PHP）；会议提案、重复编辑器；依赖 Nextcloud 服务器 |
| [calcom/cal.diy](https://github.com/calcom/cal.diy) | 51,204 | MIT | Cal.com 社区分支（Next.js + Postgres）；README 自述非生产、移除多租户/团队能力；仅作预约模型对照 |
| [Zackriya-Solutions/meetily](https://github.com/Zackriya-Solutions/meetily) | 33,902 | MIT | Tauri + Rust + Next.js；本地会议转录/摘要，PRO 付费门控；与 FlowDesk 的录音/ASR 非目标对照 |
| [rcaelers/workrave](https://github.com/rcaelers/workrave) | 1,870 | GPL-3.0 | Windows/Linux/macOS；微/长休息与每日上限、活动计时、休息统计；成熟参考 |
| [hovancik/stretchly](https://github.com/hovancik/stretchly) | 6,731 | BSD-2-Clause | Electron 跨平台；双层节奏、DND/锁屏抑制、break health；自述部分系统检测 Not Reliable |
| [slgobinath/safeeyes](https://github.com/slgobinath/safeeyes) | 1,791 | GPL-3.0 | Linux only；插件化休息、插件 Smart Pause/DND；仅作机制参考 |
| [RMoura98/yonder](https://github.com/RMoura98/yonder) | 23 | MIT | Tauri 2 + Rust；Smart pause 抑制栈、60 分钟上限、渐进提醒；2026 新项目 |
| [Odyphus/OpenCareEyes](https://github.com/Odyphus/OpenCareEyes) | 149 | Apache-2.0 | Windows（Python/Qt）；渐进不抢焦点卡片、抑制原因栈、宽松退出；2026 新项目 |
| [monkeytypegame/monkeytype](https://github.com/monkeytypegame/monkeytype) | 21,283 | GPL-3.0 | Web 云服务（SolidJS + Node/Mongo/Redis）；PB/streak/活动日历/云排行；只借个人留存机制，不做云社交 |
| [aradzie/keybr.com](https://github.com/aradzie/keybr.com) | 4,940 | AGPL-3.0 | Web（React）+ 云账户；自适应课程、目标预测；与 FlowDesk 不存文本的边界不符 |
| [tauri-apps/plugins-workspace](https://github.com/tauri-apps/plugins-workspace) | 1,881 | Apache-2.0 / MIT | Tauri 2 官方插件：updater 2.14.1（minisign/防降级/NSIS）、global-shortcut 2.4.1、notification 2.8.1（桌面动作自 2.6.0 起）等 |

## 附录 B：基线核对中的文档漂移（建议另开 docs 提交修正）

- `README.md` 页面表缺少“前台时长”一行；待办段落仍写“五个子页签 / 今日输入”，而 `frontend/TodoPageHeader.tsx:17-23` 实际是 6 个页签（工作台/日历/四象限/清单/归档/会议）。
- `README.md:112` 的本地数据库清单未列 `foreground.sqlite`；`src/runtime/startup.rs:70-71` 实际使用它保存前台时长与分类。
- `README.md:114` 只点名 `activity.sqlite` 与 `network.sqlite` 不参与 MongoDB 同步；按代码实际，`foreground`、`categories`、`todos`、`meetings` 也不同步。
- `TODO_ROADMAP.md` 以 v3.5.3 为基线，若继续维护，应标注已落地项与新基线（见第 7 节）。
