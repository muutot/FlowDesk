# FlowDesk 流迹

一个基于 **Tauri 2 + React + Rust** 的私密键鼠输入洞察工作台。默认启动原生桌面窗口，不再打开 localhost 网页。复用原有 Windows Raw Input / Hook、SQLite / MongoDB 日统计，新增本地分钟级活动分析。

## 启动桌面端

Windows 构建环境：Node.js 22+、Rust stable MSVC、Visual Studio C++ Build Tools（含 Windows SDK）、WebView2 Runtime。

```powershell
npm install
npm start
```

- 关闭窗口：收起到系统托盘，继续采集。
- 托盘左键：默认单击打开悬浮总览；可在偏好设置 → **启动与系统** 配置左键单击打开悬浮总览与左键双击打开主界面（见下方「托盘左键设置」）。托盘菜单：打开主窗口、暂停 / 继续、保存并退出。
- 单实例运行：重复启动只唤起已有窗口。
- 开机自启动：偏好设置 → **启动与系统 → 开机自动启动**。开关写入当前用户注册表 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`（值名 `FlowDesk`；旧值 `InputDesktop` 与 `Keymouse` 也会被识别并在关闭开关时删除），指向当前 exe 并附带 `--tray` 参数，登录后静默进入托盘开始采集；无需管理员权限，卸载前在设置里关闭即可删除该值。设置页读取的是注册表实际状态，重复开启/关闭是幂等的。
- 托盘左键设置：偏好设置 → **启动与系统** 提供「托盘左键单击打开悬浮总览」（默认开启）与「托盘左键双击打开主界面」（默认关闭）两个开关，保存在数据目录的 `tray-settings.json`（先写 `.tmp` 再 rename 原子替换，缺失或损坏时回退默认值）。两项同时开启时，单击会等待系统双击间隔后再打开悬浮总览，以便与双击区分；关闭单击后左键单击不再触发操作，右键菜单始终可用。
- 隐私采集控制：偏好设置 → **隐私 → 采集排除** 可按进程文件名（不区分大小写）忽略前台应用；被忽略应用在前台时，按键、点击、滚轮、按键反馈与前台时长都不计入，切回其它应用或移除忽略后恢复，历史记录保持不变。忽略浏览器会忽略整个浏览器进程，不识别窗口标题或隐私窗口；网络流量没有按应用归属，不受排除列表影响。列表保存在数据目录的 `privacy-settings.json`（原子写入），详见下方「隐私采集控制与锁屏自动暂停」。
- 锁屏自动暂停：锁屏或 Windows 会话断开时通过系统会话通知（`WM_WTSSESSION_CHANGE`，事件驱动，无轮询）自动暂停键鼠、前台时长与网络采集；解锁或重连只清除自动暂停，手动暂停仍保持，需要手动继续。托盘提示/菜单、悬浮总览、主界面状态与隐私页都会显示暂停原因。
- 已构建程序也可通过 start.bat 启动，脚本不会打开浏览器。

### 低占用托盘与按键反馈

- 关闭主窗口或悬浮窗会**销毁对应 WebView**，不是只隐藏。全部界面关闭后仅保留原生采集器、托盘和数据库，重新打开时按需重建界面（比保留隐藏窗口略慢）。主窗口位置、大小和最大化状态会保留。
- 可用 `flowdesk-desktop.exe --tray` 直接启动到托盘，启动过程也不创建 WebView。
- 自动保存按首次待保存事件开启固定窗口；没有新数据时没有周期性保存定时器，不重复写整天数据。连续输入仍按配置的 `save_interval_secs` 保存，失败会重试，退出前仍保存。
- 偏好设置 → **按键反馈动画**：默认开启。按下键盘时对应键位即时回弹/点亮，鼠标按下和滚轮方向也有反馈。开关会记忆，并同步到悬浮窗；“减少动态效果”和系统减少动态偏好优先。
- 动画只在热力图可见时订阅输入，使用有限时长的单键动画，不重绘整个 React 工作台；关闭、隐藏或最小化时停止。键盘计数仍按释放事件，不因长按重复动画而增加计数。
- 键位数字独立于图表刷新：实体键释放后收到权威计数，经约 8ms 小批 IPC 直接更新对应数字、提示与无障碍标签，不等待整份报表，不在每次按键时重绘工作台。动画关闭或减少动态效果时数字仍更新。历史区间不混入今天的输入；报表基线与事件版本防止慢报表回退或重复计数。无可见键位界面时不保留实时数字订阅。
- “几乎零”指尽量接近零的**空闲 CPU**，不是零内存或零采集成本：输入钩子、数据库、托盘和运行时必须保留；高回报率鼠标仍会产生系统输入消息。
- 长时间范围报表逐条合并分钟明细并汇总，只保留当前分钟、应用/每日总数与最近 30 个会话；历史应用名称完整保留。JSON 备份逐条序列化活动明细，包含未保存记录和压缩归档。主 SQLite 的同次日统计、峰值和应用统计在一个事务中保存，相同快照不重复更新。报表按持久化版本缓存历史聚合与归档日摘要，连续输入刷新只叠加内存增量，不重复扫描整段数据库或解压历史归档。
- 前端与 Rust 图标内存缓存各限制为 256 项 / 2 MiB；全部窗口关闭时释放 Rust 内存缓存，在途请求不会重新填充。提醒关闭时不读取或克隆待办与会议列表。

### 键盘为零 / 保存失败 / 托盘不见

- 默认 `rawinput` 后端同时采集键盘与鼠标，不再依赖可能因回调超时被 Windows 静默移除的低级键盘 Hook。键盘按释放计数，按下只用于可关闭的动画；Menu 位于右 Win 与右 Ctrl 之间。
- 如果三种问题同时出现，先检查**进程完整性级别**。低完整性进程可以读到数据库，但 Windows 的强制完整性控制会限制写入和桌面交互；文件的普通 ACL 看起来可写不代表该进程能写。**exe 本身或其来源目录继承的 Low 标签也会使普通终端启动的程序降为 Low**；应复制到普通目录部署，而不是降低数据库安全级别。
- 程序启动时检查进程权限与两个 SQLite 数据库的实际可写性，失败会明确提示，而不是进入“正在采集”但无法保存的状态。不会自动管理员提权、修改 ACL、清空数据库或删除 WAL/SHM。
- 用普通 PowerShell 对实际 exe 运行 `flowdesk-desktop.exe --diagnose`，同时用 `icacls <exe路径>` 查看是否继承了 Low 标签。此命令只输出权限信息，不打开界面、不启动监听、不写数据库；`desktop_access: false` 时退出码为 2。设置页也会显示当前权限。
- JSON 备份包含未保存的日统计、应用统计与分钟活动；保存失败仍尝试导出可恢复快照，并在备份中标明 `unflushed_snapshot` / `save_error`。该能力不能热更新到已运行的旧二进制；切换版本前请妥善处理旧进程中的未保存数据。
- 托盘使用内嵌图标并保持应用级引用；冒烟测试会查询 Shell 返回的图标矩形，而不只判断 Rust 对象是否创建成功。Windows 是否把图标折叠到托盘溢出区仍由系统设置决定。

## 构建与检查

```powershell
npm run check                 # TypeScript + 前端统计测试
npm run build                 # 生产前端，打包进 Tauri
cargo test --workspace        # Rust 采集/数据库/活动分析回归测试
cargo build -p flowdesk-desktop --features custom-protocol
npm run test:desktop          # 真实 WebView2 -> IPC -> SQLite 冒烟测试
npm run dist                  # 生产桌面程序与 Windows NSIS 安装包
```

首次克隆可运行 `npm run hooks:install`（`npm install` 的 `prepare` 也会调用）启用 `.githooks` 下的提交信息与发布文件门禁，CI 环境自动跳过。发布由推送 `vX.Y.Z` tag 触发，本地准备脚本、正文格式与回滚步骤见 [docs/RELEASE.md](docs/RELEASE.md)。

输出：target/release/flowdesk-desktop.exe 与 target/release/bundle/nsis/。发布 CI 会先锁定并校验发布提交、版本锚点与 `RELEASE.md`，并行运行前端/Rust 校验并构建、反汇编确认主程序不含 AVX-512 指令、运行原生 IPC 冒烟测试，在确认主程序与至少一个 NSIS 安装包存在且非空后生成覆盖全部上传产物的 `sha256sums.txt`，先创建 draft Release 上传正文与全部产物，全部成功后才公开；缺少产物或校验失败时不会发布。

WebView2 用户数据目录默认放在 exe 同级的 `webview-data/`，避免程序与默认 `%LOCALAPPDATA%` 位于不同磁盘时 WebView2 创建窗口失败（`0x800700AA` / `0x8000FFFF`）。如需改到与 exe 同盘的其它位置，启动前设置环境变量 `FLOWDESK_WEBVIEW_DATA_DIR=<目录>`（兼容旧变量 `INPUT_WEBVIEW_DATA_DIR` 与 `KEYMOUSE_WEBVIEW_DATA_DIR`，请将 `<目录>` 替换为目标路径），空值会被忽略，相对路径按 exe 所在目录解析；launcher 和托盘菜单启动的应用也会继承该变量。`--smoke-test`、`--interaction-test` 与 `--resource-test` 等验证模式始终使用临时目录中的独立 WebView profile，并忽略上述环境变量。

可复测托盘资源占用（使用独立临时数据库，测试结束后自动退出）。验证模式强制使用默认配置和临时目录中的 config/db/log 根，不读取用户 config.json、工作目录数据库或 `FLOWDESK_`/`INPUT_`/`KEYMOUSE_` 环境变量覆盖；配套脚本也会清理这些环境变量：

```powershell
.\scripts\measure-desktop.ps1              # 采集开启、直接托盘启动
.\scripts\measure-desktop.ps1 -AfterUi     # 销毁/重建界面验证 + 收起后采样，禁用采集
```

若构建目录带 Low 标签，请先把 exe 复制到普通目录，再用 `-Exe <复制后的exe路径>` 指定测量程序。

结果保存在 `build/resource-native-tray.json` 和 `build/resource-after-ui.json`，分别记录 CPU 时间、工作集、私有提交内存、线程及子进程；短时空闲采样为 0% 不代表持续输入/保存期间也没有开销。

内置浏览器只用于开发预览：npm run dev 后打开 [预览](http://127.0.0.1:1420/)。真实采集只在桌面端可用；[显式演示模式](http://127.0.0.1:1420/?demo=1) 使用标明的固定示例，不监听全局键鼠，不读真实数据库。演示模式同时提供待办与会议示例数据（覆盖各字段、四象限、多层子项、我的今天、保存筛选与日/周/月重复会议，周期会议在不同日期带有各自独立的总结、备注与待办关联），可在内存中新增、编辑和删除，刷新后恢复初始示例，不会写入本机文件。

## 工作台与统计

默认统计时段可在偏好设置 → **默认统计时段** 中配置：可选今天 / 本周 / 本月 / 近 7 天 / 近 30 天，切换后立即应用到当前工作台并记住选择（仅写入本机 localStorage）；未设置时工作台默认近 7 天，悬浮总览始终默认今天，自定义区间不会保存为默认。自定义时段跨度不限，实际统计从所选开始日与范围内最早有数据的日期中较晚者开始（范围内无数据时保持所选开始日）；超过一年不对比前一时段，不生成每日序列、只返回汇总数据，也不显示每日趋势图。

| 页面     | 能力                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| -------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 总览     | 键盘 / 点击 / 输入活跃秒数 / 峰值速率，一年内等长时段比较，趋势与常用键、应用排行                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| 趋势分析 | 日趋势、24 小时分布、输入结构、覆盖日期、活跃分钟、会话数量                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| 键鼠热力 | 全键盘、F 区、功能/导航区、数字小键盘、鼠标轮廓热区及完整键位排行                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| 应用洞察 | 前三大应用集中度、搜索与多指标排序、输入构成、活跃投入对比与每应用输入强度                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| 网络流量 | 实时下载/上传速度、所选时段与累计总量、每日上下行趋势图与明细表、网卡选择（自动/全部/指定）；后台低频采样网卡累计字节数，仅保存每日上下行总量                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| 活动会话 | 会话时长分布、开始时段分布、平均/最长活跃时长及最近会话时间线                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| 待办清单 | 五个子页签：工作台（今日输入+到期/逾期+接下来）、日历（接入会议日历的日/周/月视图外观并保留拖动改期，周视图分四列：周一单列，周二三、周四五、周六日各占一列；计划日期是今天的条目（含子项与已完成）按手动顺序显示在今天的格子和日视图中，以淡紫色左侧强调条与浅紫渐变区分，今日重点以金色 ★ /「重点」徽标标记；已完成条目保留在「我的今天」并显示删除线；其他日期按条目的计划日期显示「当日计划」（淡紫色虚线强调条只读显示，不可拖动、无移出按钮、可点开详情，已完成条目显示删除线且不可拖动，日视图附「当日计划」徽标），已由截止日期或创建日期落在当天的条目仍按普通条目显示并可拖动，图例含「我的今天」「当日计划」「重点」；点条目上的 × 或「移出今天」只清除计划日期（不改截止日期），顶层条目从今天的格子拖到其他日期会在改期成功后同时移出「我的今天」，子项请在详情中改期）、四象限（顶层条目按自身截止日期与优先级落位并显示其截止与标签，行内标题显示最深未完成子项的“父项-子项”路径，子项全部完成时只显示父项）、清单（双击父条目行或点箭头展开/折叠子项、父子项/搜索/清空已完成；智能视图含「今天」与按需加载的「已完成」，「已完成」旁的「归档」按钮把已完成条目移入按需加载的归档页签；智能视图「今天」同时列出截止日期是今天与已加入「我的今天」的条目）；清单「新增」弹窗支持本地自然语言解析“明天 15:00 !高 #工作”“每周一”“每月”；识别结果在保存前可按字段一键取消，取消的片段原样回到标题，且不写入 todos.json；清单可保存本地筛选条件（标题/备注/标签/优先级/日期/状态）并只写入 localStorage，支持 A 打开新增弹窗、/ 聚焦搜索、J/K 切换任务、0 清除筛选的快捷键；工作台的「我的今天」列出计划日期为今天的未归档条目（含已完成，最多三项重点，并显示未完成条目的预估分钟数），每行单行显示行首拖动手柄、标题、截止日期与操作按钮（标题过长省略），重点条目带金色星标，已完成条目显示删除线与勾选标记且不参与排序与重点；到期/逾期行可直接加入今天或标记完成，清单中顶层条目与任意层级子项也可通过行内按钮加入/移出今天（已加入时按钮高亮并切换图标，同时提示可在「日历」查看），加入/移出通过写入或清除条目的计划日期实现、不改截止日期，无截止日期的新待办可在保存时勾选加入，可拖动行首手柄（或聚焦手柄后按 ↑ / ↓）按执行顺序手动排序（只写 localStorage）；跨天未完成的计划条目进入「昨日待整理」而不是自动滚入今天，五步周回顾可按步骤选择目标待办并记录本轮决定，浏览器预览只在内存中生效；“重要”仅指高优先级（priority &gt;= 3），中优先级不算重要；条目支持多层子项（含顶层最多 5 层）的编辑、手动排序与逐层嵌套显示，折叠/前 N 项/隐藏/全部四种清单显示方式在每一层生效，详情页可对任意子项继续添加下级子项（新增子项输入框位于子项列表上方，新子项排在同级最前，已有子项顺序不变），详情「子项」页签会按需加载并列出已完成或已归档的直接子项（清单中仍只显示未完成子项），已完成或已归档的条目不能再添加下级子项，详情页「父项」选择器按层级逐级展开（默认只显示顶层候选，点击箭头逐层展开，打开时仅展开当前父项所在路径；搜索可直达任意层级并保留祖先路径），可把条目改挂到任意未完成且移动后不超过 5 层的父项下（选「无（顶层）」移回顶层，重复任务需先取消重复规则，已完成/已归档条目不可修改）；清单页每条未完成条目不再带行首手柄，直接从条目行空白处拖动：智能排序下拖到同级条目的上/下边缘会显示插入线并调整顶层或同父项下的子项顺序，拖到另一条待办中间设为它的子项，拖到顶部「拖到此处设为顶层」区域移回顶层，整棵子树随行且新父项下最多 100 个子项（其他排序下边缘拖动不触发排序），完成/重开沿整棵子树双向级联，父项可在详情中切换「手动完成」（新建条目与子项默认开启，可随时关闭）：开启后子项全部完成不会自动完成父项，需手动勾选父项（重开任一子项仍会重开父项），删除移除整棵子树、截止日期与时间、优先级、标签、备注、进展记录；重复规则仅适用于有截止日期的顶层任务，完成后生成下一实例（含由最后子项自动完成顶层父项；开启手动完成的父项需手动完成后才生成下一实例），子项与无截止日期任务不能设置重复规则；本周已完成/进行中清单按层级与缩进导出为文本；会议子页签是日/周/月日历（周视图同样按四列分组），右上角「增加会议」打开编辑弹窗，支持不重复与每天/每周/每月重复、重复间隔、每周指定星期与包含当天的结束日期，周期会议用蓝色、一次性会议用金色区分（附文字图例与标记），点击日历中的任意会议打开该次日程的编辑弹窗：主题、开始时间、时长、提前提醒和周期规则作用于整个系列，地点、备注、会议总结和关联待办只属于所选日期的那一次会议，各次日程之间互不共享（顶部上下文栏标明当前编辑的是哪一次）；会议编辑弹窗按「基本信息 / 关联待办 / 会议总结 / 周期与预览」分页签，基本信息页签可设置提前提醒（留空用全局，0 秒表示仅在开始时提醒，最多 1 天），会议总结为多行文本域（最多 10000 字符，只保存在该次日程），关联待办页签只列出该次日程已关联的待办（最多 50 条，已删除待办留下的失效关联可一键清理），通过「添加关联」弹窗搜索并勾选可关联待办后加入草稿，保存会议时生效；待办详情「关联会议」页签按日程列出已关联会议（显示日期与当次地点，已不在当前周期的记录标记「不在当前周期」），通过「添加关联」弹窗搜索并勾选可关联日程后保存，列表内可直接取消关联；两处已关联列表中的条目可直接点击跳转（待办详情的关联会议定位到对应日期并打开该次日程编辑弹窗，会议编辑弹窗的关联待办打开对应待办详情），「取消关联」仍为独立按钮；两处复选列表均采用对齐的卡片式行布局 |
| 偏好设置 | 应用分类（含把旧名称合并到新名称，历史使用时长一并归入；待归类应用可用独立按钮一键添加到内置「其它」，误归类可在「其它」（No Kind）页签取消移回待归类；前台时长页「最常占用应用」不显示归入内置「其它」的应用）、开机自启动、托盘左键单击/双击行为、默认统计时段、深浅色、减少透明度与动态、立即保存、键鼠统计 JSON 备份 / 恢复、CSV 报表、隐私（前台应用采集排除与锁屏自动暂停说明及当前状态）、高级配置（直接编辑 `config.json` 的全部字段，保存前按启动规则校验并原子写入，重启后生效）；待办 JSON 导入前显示版本与顶层/子项/总条数，确认后整体替换；桌面端导入、“清空已完成”或“清空归档”前会保存同一份本地快照，可用“恢复清单快照”撤销最后一次操作                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |

### 悬浮总览

在总览或其他页面点击标题区的“悬浮总览”，或左键单击系统托盘图标（可在偏好设置 → 启动与系统关闭单击或开启双击打开主界面），即可打开独立的置顶小窗。窗口默认 440×620、无原生边框和独立标题栏、可拖动和缩放，顶部固定栏第一行整合应用图标、软件名、运行状态、完整工作台和关闭按钮，第二行放置今天/本周/本月/7 天/30 天切换与右侧日期范围；最小窗口宽度下该行仍保持单行，日期范围靠右对齐。面板默认显示今天，包含键盘、点击、输入活跃、峰值速率、网络实时速度与所选时段流量合计、24 小时趋势、主键盘区热力图和主要应用；热力图去掉 F 区，并在同一行用方块显示左右中键、侧键与四向滚轮频次。指标卡与应用卡均为单行排列，各分区直接融入底层玻璃。右键托盘菜单可打开完整软件。

### 隐私采集控制与锁屏自动暂停

- 偏好设置 → **隐私 → 采集排除** 提供手动输入与「从已观察应用中选择」（来自前台历史库中出现过的进程名，忽略后仍保留历史）。输入会规范化为进程文件名：去掉首尾空白/引号与路径前缀（如 `C:\Apps\Code.exe` → `Code.exe`），按不区分大小写匹配；通配符、控制字符、`unknown` 占位名会被拒绝，最多 128 个应用、单个名称最多 160 字节。
- 忽略列表保存在数据目录的 `privacy-settings.json`（`{"ignored_apps":[...]}`，先写 `.tmp` 再 rename 原子替换），读取时遇到损坏文件回退为空列表并告警，无效或重复条目在加载时清理；保存失败不会改变正在生效的列表。该文件不参与统计数据库、JSON 备份或 MongoDB 同步，浏览器预览只读。
- 被忽略应用处于前台时，监听器在按键反馈、计数与变更通知之前丢弃键盘、点击和滚轮事件；前台采样器立即封存该应用已打开的会话，不产生新的前台时长。切回其它应用立即恢复统计；将正在前台的已记录应用加入忽略列表会从保存时刻封存，移除忽略后在下一个焦点/采样边界恢复，历史记录保持不变。
- 忽略按整个进程文件名生效：忽略浏览器会忽略其所有窗口，不读取窗口标题，也不识别隐私窗口。网络流量没有按应用归属的统计，排除列表不影响网络采集；只有手动暂停或锁屏/会话自动暂停等全局暂停会暂停网络流量。
- 暂停来源分为手动暂停、锁屏（`WTS_SESSION_LOCK` / `WTS_SESSION_UNLOCK`）与会话断开（`WTS_CONSOLE_DISCONNECT` / `WTS_REMOTE_DISCONNECT` 及对应重连）自动暂停，以及导入/退出过程中的内部操作暂停。Windows 原生监听窗口注册 WTS 会话通知（`rdev` 监听器使用独立隐藏窗口），解锁或重连只清除自动来源，不会覆盖手动暂停；托盘提示与菜单、悬浮总览、主界面状态和隐私页按来源显示「手动暂停」「锁屏自动暂停」「会话断开自动暂停」或组合原因。

### 网络流量统计

- 网卡累计计数器通过 Windows IP Helper（`GetIfTable2`）读取；没有窗口可见时约每 5 秒采样一次并累计到当天，有可见界面订阅实时速度时切到每秒刷新。关闭所有窗口后不保留 WebView、前端订阅或轮询定时器，只保留这一个低频原生采样线程。
- 历史只保存每个本机日期一行的上传/下载字节总量（`db/network.sqlite`），支持日趋势、所选时段与累计合计（报表接口仍保留本月汇总）；所选时段起始日自动收缩到范围内最早有流量的一天（无流量时保留所选开始日），超过一年不生成每日明细，只显示所选时段合计并隐藏每日流量趋势图与明细表；不保存 URL、域名、数据包内容、IP 或 MAC 地址，不读取连接明细。界面与日志中的网卡名称只来自系统接口表描述。
- 网卡策略可为自动（优先物理网卡，连续 30 秒无流量且另一张已连接网卡累计更多时切换）、全部已连接网卡或指定网卡；选择按接口 GUID 保存在数据目录的 `network-settings.json`，不写入 `config.json`。可通过 `config.json` 的 `network.enabled` 关闭采样（默认开启）。
- 偏好设置的「数据备份」提供网络流量导入与导出：导入 TrafficMonitor 的 `history_traffic.dat` 前先预览天数、日期范围与上下行合计，确认后才写入。文件按 TrafficMonitor 的 `YYYY/MM/DD 上传/下载` 行解析（单位 KB = 1024 字节，旧版只有单个数值的行按下载计，同一天多行相加，无法解析、全零或晚于今天的行忽略）；只替换文件中出现日期的 FlowDesk 每日流量，文件中没有的日期保持不变。导入前先暂停采集并把待落盘流量写入数据库，写入后重新加载今日累计并建立新的计数基线。导出可选 TrafficMonitor 兼容的 `history_traffic.dat`（`lines: "N"` 头、按日期倒序、字节按 KB 向下取整并省略不足 1 KB 的日期）或 CSV 表格（`date,up_bytes,down_bytes`，保留精确字节数），均包含尚未落盘的今日数据。
- 暂停采集时不读取计数器、不累计暂停期间流量，恢复后从新的基线继续。键鼠统计 JSON 备份包含可选的 `network` 日总量字段，导入时按日期合并或替换且重复恢复不累加；不含该字段的旧备份不会清空现有网络流量。

### 统计口径（不要把计数当成生产力评分）

- **键盘**：按释放事件计数，沿用原采集口径；峰值 KPS 是一秒窗口最大键数，不是 WPM。
- **点击**：按鼠标按下事件计数，滚轮方向事件独立统计，不混入点击；不统计鼠标移动距离。
- **鼠标移动**：移动包在应用归因和统计之前立即丢弃，不记录轨迹、距离、速度或坐标。
- **输入活跃时长**：分钟内用 60 位秒位图记录有输入的秒；跨应用去重。不把无输入的阅读/观看时间视作活跃，也不称为专注时间。
- **平均速率**：按键数 / 有输入的分钟数，不是按键数 / 全部经过时间。
- **会话**：约五分钟无输入后分成新会话。边界显示到分钟，时长是活跃秒数，而非会话跨度。
- **对比**：生效时段在一年以内（≤366 天）时与前一个等长日期区间比较；超过一年（≥367 天）不对比前一时段，也不生成或返回每日序列（仅返回汇总数据），界面不显示每日趋势图（网络流量页同时隐藏每日明细表），CSV 导出跳过每日部分。基期为零时不生成虚假百分比。
- **历史覆盖**：旧库只有日统计，无法回填分钟时段与活跃时长。界面显示分钟明细开始记录的日期；所选时段早于该日期时，趋势分析与总览页会说明输入活跃时长与按小时统计只覆盖该日期之后的记录，而键盘输入、鼠标点击、滚动事件与输入结构覆盖所选时段内所有有数据的日期。

### 本地数据与兼容

- 便携式存储：`config.json` 与日志保存在 exe 同级目录；monitor.sqlite、activity.sqlite、network.sqlite、fallback.sqlite 等数据库统一保存在 exe 同级的 `db` 子目录；网卡选择单独保存在数据目录的 `network-settings.json`。首次运行会把旧版 `%APPDATA%/dev.input.desktop` 里的数据库复制（不删除）到 `db` 目录；桌面端缺少 `config.json` 时会继续使用工作目录中已有的裸 `monitor.sqlite`，不会默默切到空库。新生成的 `config.json` 将数据库路径保存为相对路径并相对 `db` 目录解析，移动便携目录后仍指向新目录；配置中试图用 `..` 逃出 `db` 目录的相对路径会在启动时被拒绝。便携模式下新建或读取的 `config.json`、`db` 与 `logs` 目录会尽力收紧为仅当前用户与 SYSTEM 可访问的受保护 DACL（失败时仅告警，不阻断启动）；由于同目录还保存 `todos.json`、`meetings.json`、`reminders.json`、`tray-settings.json`、`privacy-settings.json` 等状态文件，便携目录本身仍应放在用户私有位置，不要放在共享或允许其他用户写入的目录。兼容 API 服务从工作目录读取 `config.json`。可在设置页看到实际目录。偏好设置 → **高级配置** 可直接查看和修改 `config.json` 的全部字段：保存前按启动规则逐项校验（SQLite 表名合法性及保留字/`sqlite_` 前缀、路径合法性、枚举值、数值范围、日志大小关系、MongoDB 数据库名与主机项保留字符、只含空白的同步口令与 API 令牌等）并逐字段提示错误，以 `config.json.tmp` 写入后原子替换，便携模式保持私有 DACL 且相对路径原样保留；存在未完成的同步日志（`sync_journal.json`）时不允许修改数据库目标、备份/回退设置或同步设备标识（按日志记录的目标身份精确判断，修改非活动字段不受影响）；若旧进程在切换目标后又写入了旧目标的同步日志，下次启动会把该日志备份为 `sync_journal.previous-target*.json` 后以新目标启动，避免丢失未同步记录；所有字段重启 FlowDesk 后生效。网卡选择仍在网络流量页的 `network-settings.json` 中设置，不在该页重复。

原有 MongoDB / 加密 / fallback 配置继续可用。**新增 activity.sqlite、network.sqlite 与 privacy-settings.json 仅本机保存，暂不参与 MongoDB 同步**；键鼠统计 JSON 备份包含日统计、活动明细、前台时长与每日网络流量。覆盖导入（overwrite）会按备份覆盖到的每个本地日期整日替换日统计、应用统计、前台时长、分钟活动明细与网络日记录（该日期原有而备份未包含的分钟/应用行也会移除），备份未涉及日期的记录保持不变；合并导入（merge）累加计数；重复恢复同一文件不累加计数。恢复前需要明确确认，并建议先备份。

桌面端只通过受限 Tauri IPC 访问统计，不启动 HTTP API。文件读写权限只由用户打开/保存对话框选择的路径授权，不授予整盘权限。
待办清单是内置页面，不是可安装扩展：Tauri 2 的插件在编译期静态链接进 exe，运行时无法加载第三方扩展，所以「插件化」需要另建清单格式、页面注入点、沙箱与 CSP 放宽。待办 JSON 导入先在桌面端预览版本和顶层/子项/总条数，确认后才整体替换；“清空已完成”会先确认要删除的已完成行数（含父项和子项），只删除已完成但未归档的条目；归档页签的“清空归档”会单独确认并只删除已归档条目。完成条目不会自动归档：已完成的条目仍留在清单的「已完成」智能视图中，不进入常规清单、四象限等视图（仅仍保留计划日期的已完成条目会继续显示在「我的今天」与日历对应日期的计划中，并带删除线）；只有点击「已完成」旁的「归档」按钮后才会移入「归档」页签，归档页签可搜索、打开详情、移回已完成、标记为未完成（恢复）或删除。已完成与归档条目不随常规列表加载，「我的今天」与日历只额外按需读取带计划日期的未归档条目（含已完成），其余已完成与归档条目分别在打开「已完成」或「归档」时按需读取；打开某条待办的详情时，若其子项中有已完成或已归档条目，会按需拉取该条目的家族行，让详情「子项」页签列出全部直接子项并支持完整排序（清单仍只显示未完成子项）；常规视图的「今天完成」、子项进度、已完成与归档计数由后端摘要提供，导出/备份与会议中已关联的已完成/归档待办仍按需读取。桌面端导入、“清空已完成”和“清空归档”前都会保存同一份本机可恢复快照，误操作后可用「恢复清单快照」撤销最后一次操作，浏览器演示模式只预览计数、不会写入本地数据，也不涉及云同步。待办条目单独保存在 exe 同级的 `todos.json`（schema v10；先写 `.tmp` 再 rename 原子替换，损坏文件改名为 `.bad` 保留现场，版本号高于本程序的文件一律不改动且暂停待办写入（导入有效备份后恢复），读取失败且无法保留原文件的损坏文件同样暂停写入；只读、加载失败与隔离后的 `.bad` 路径会通过待办页的常驻健康警告显示），不进入键鼠统计与 JSON 备份。旧版 v1–v5 文件在读取时补默认值；v6 新增 `sort_order` 保存手动排列的子项顺序（现在也保存未完成顶层条目的手动顺序，顶层完成后清除对应槽位，重新打开时回到视图顺序），旧文件按原有顺序编号；v7 新增 `recurrence_anchor_day` 保存每月重复的锚点日，旧文件按当前截止日推导，短月落到月末后仍回到原锚点日；v8 新增 `manual_complete` 保存父项的「手动完成」开关（新建条目默认开启、显式关闭后恢复自动完成，旧文件缺省为关闭）；v9 新增 `archived`（默认 false）区分已完成与已归档，旧文件中的已完成条目读取为未归档；v10 新增 `planned_date` 保存「我的今天」的计划日期（可为空，完成与归档保留，重复任务下一实例不带计划日期），旧文件缺省为未计划，下一次写入落盘为 v10。子项支持多层嵌套，含顶层最多 5 层，每个父项最多 100 个直接子项；顶层上限 500 条，总条数沿用 50500 条上限；标题 200 字符、备注 2000 字符、单个标签 24 字符且最多 8 个、进展单条 500 字符且最多 200 条，前后端用同一套字符计数规则校验。会议单独保存在 exe 同级的 `meetings.json`（schema v4，独立于 `todos.json` 与待办快照；同样先写 `.tmp` 再 rename 原子替换，损坏文件改名为 `.bad` 保留现场，版本较新或无法安全读取时暂停会议写入并提示修复或移走文件后重启），不进入键鼠统计与 JSON 备份。会议按系列保存而不是展开为逐条实例：每天重复支持间隔 1–99 天；每周重复锚定起始日期所在周、按间隔周数重复并可多选周一到周日；每月重复锚定起始日，短月落到当月最后一天，回到有该日的月份仍使用原日期；结束日期包含当天。v3 将地点、备注、会议总结和关联待办从系列级字段移入按 `YYYY-MM-DD` 索引的 `occurrences`，每个周期日期各自保存、互不共享；读取 v1/v2 文件时旧系列级内容在内存中挂到下一次（含今天）发生的日程上，已结束的系列挂到最后一次日程，一次性会议保留原日期，原文件不改动、下一次写入自动升级为 v4；内容全空的周期记录不保存。v4 新增可选的 `reminder_lead_seconds`（0–86400 秒）保存会议系列的提前提醒覆盖，缺省跟随全局设置，0 表示仅在会议开始时提醒；读取 v3 文件时保留已有 `occurrences` 并默认跟随全局，下一次写入升级为 v4。标题 200 字符、地点 200 字符、备注 2000 字符、会议总结 10000 字符，时长 1–1440 分钟，最多 500 个会议系列，单个会议最多保存 1000 个周期记录；每次日程最多关联 50 条待办（`occurrences[date].todo_ids`，去重并裁剪空白，单个 ID 最多 128 字符），关联只保存在会议侧、待办文件与 schema 不变，失效关联在会议编辑弹窗中可一键清理；修改周期规则后不再匹配的日期记录会无损保留但不在日历中显示（待办详情会标记为「不在当前周期」，仍可取消关联），把周期会议改为一次性会议只保留所选日期那一次的内容并在保存前提示其余日期将被删除；前后端使用同一套校验规则。编辑周期会议时，当前编辑的日程与时间收在弹窗标题栏的类型标签旁，修改范围说明收在标签内信息按钮中按需展开，提醒只在需要时显示。

桌面提醒：待办截止日期/时间与会议开始时间临近时弹出 Windows 通知。调度是**到点唤醒**而不是轮询——每轮算出最近的一个将来时刻（含周期会议的下一次发生）并精确 sleep 到那一刻（或等到待办/会议列表变化），列表空闲时零唤醒，所以收进托盘、没有任何窗口时也能收到提醒。提前提醒分钟数可在「偏好设置 → 启动与系统」调整（5–120），待办与会议都会在提前时刻和到点/开始时各提醒一次；待办可在详情中单独设置提前时间（留空跟随全局，0 表示到点提醒，最多 1 天），会议可在编辑弹窗「基本信息」中按整个系列单独设置提前时间（留空跟随全局，0 秒表示仅在开始时提醒，最多 1 天），会议级设置覆盖全局提前分钟数；已完成待办与已过去的会议时刻不提醒，重启或重新开启提醒后不补发已错过的提醒。

Windows 只会为**已注册 AppUserModelID** 的应用显示 toast，而这个程序是可移植 exe、默认没有注册——未注册时通知会被**静默丢弃**（不报错、界面无反应）。因此启动时会把 `app.config().identifier` 写到 `HKCU\Software\Classes\AppUserModelId` 并把当前进程设为该 id；不需要管理员权限，也不需要开始菜单快捷方式。命令行可用 `--notify-test` 验证整条投递链路：成功打印 `notify_ok=true` 并以退出码 0 结束，失败打印 `notify_ok=false` 与原因并以退出码 3 结束；附加 `--dry-run` 只验证 AppUserModelID 注册并打印同一行结果，不创建窗口也不发送通知。

## 界面设计

主窗口与悬浮面板均无系统标题栏；主窗口顶部将面包屑、状态和自定义最小化/最大化/关闭控制融入页面内容。界面品牌标记、favicon、托盘和安装包统一使用应用自带的紫青色渐变线条图标（`static/svg/logo_monitor.svg`：无背景的显示器、键鼠轮廓）。默认使用黑灰液态玻璃：深灰透明表面、分层环境色、边缘折射、细噪点与轻阴影；雾蓝、薄荷、雾紫、杏色和玫瑰色用于数字、图标、图表与热区。可切换白灰主题，浅色模式同样保留背景色彩、半透明填充与磨砂层次，不会退化为纯白卡片。提供 0–90% 连续透明度和独立的磨砂效果开关；关闭磨砂后移除全部背景模糊与噪点。日期、导出、恢复和退出弹窗统一使用居中的玻璃对话框，会话时间线使用面板内滚动；界面里的悬停提示（面板标题说明、指标说明、行内操作按钮、日历与四象限条目、柱图与趋势图等）统一为自绘的悬浮卡片，不使用浏览器原生 title 气泡；长说明在卡片内自动换行并按视口夹取位置，支持键盘聚焦触发、Esc 关闭和读屏描述。界面各面板的常显说明（工作台「我的今天」「今天与逾期」、会话、分析、设置与待办各视图）统一收进标题旁的信息按钮，悬停标题、聚焦或点击按钮时弹出；只有随状态出现的提示（浏览器预览、日期回拨）和破坏性操作弹窗里的确认警告仍直接显示。布局采用紧凑间距，窄窗口下自动换行或局部横向滚动。

界面数据通过 Tauri 事件响应式更新：输入事件在后端合并节流后推送给窗口，状态即时刷新，报表延迟合并；窗口隐藏时停止更新，不再使用前端定时轮询。

设计参考：[Glassmorphism](https://www.stylekit.top/zh/styles/glassmorphism)、[Liquid Glass](https://www.stylekit.top/zh/styles/liquid-glass)、[Solid Glass](https://github.com/deeplethe/solid-glass)。借鉴材质与层级原则，使用项目自己的 React 组件和 CSS，不引入完整 shadcn 主题依赖。

## 可选兼容 API 服务

仅在需要旧 HTTP API 时显式运行（不要与桌面端同时采集）：

```powershell
cargo run -p flowdesk --bin flowdesk-service
```

只对构建后的 dist/ 提供静态文件，不再将仓库根目录作为静态资源暴露。下面的配置与 HTTP API 文档用于此兼容模式；桌面端无需设置端口。

## Configuration

兼容 API 程序从工作目录读取 `config.json`（可选，所有字段都有默认值）。桌面端从 exe 同级目录读取配置，数据库放在同级 `db` 目录；参见上面的本地数据说明。桌面端也可在偏好设置 → **高级配置** 中编辑这里列出的全部字段（`log.max_file_bytes` 与 `log.max_total_bytes` 以 MiB 输入并换算为字节；保存前按启动规则校验并原子写入，重启后生效）。

```json
{
  "database": {
    "backend": "sqlite",
    "sqlite": {
      "path": "monitor.sqlite",
      "table": "daily_stats"
    },
    "mongodb": {
      "protocol": "mongodb",
      "database": "input_core",
      "hosts": ["localhost:27017"],
      "ssl": true,
      "replicaSet": "atlas-abc-shard-0",
      "appName": "MyApp",
      "username": "user",
      "password": "pass",
      "collection": "daily_stats"
    }
  },
  "port": 5000,
  "listener": "rawinput",
  "save_interval_secs": 60,
  "log": {
    "level": "info",
    "file": "logs/monitor.log",
    "rotation": "daily",
    "console": true
  }
}
```

### `config.database`

| Key       | Type   | Default                                          | Description                 |
| --------- | ------ | ------------------------------------------------ | --------------------------- |
| `backend` | string | `"sqlite"`                                       | `"sqlite"` or `"mongodb"`   |
| `sqlite`  | object | `{path: "monitor.sqlite", table: "daily_stats"}` | SQLite settings             |
| `mongodb` | object | (see below)                                      | MongoDB connection settings |

#### `database.sqlite` fields

| Key     | Type   | Default            | Description        |
| ------- | ------ | ------------------ | ------------------ |
| `path`  | string | `"monitor.sqlite"` | Database file path |
| `table` | string | `"daily_stats"`    | Table name         |

#### `database.mongodb` fields

| Key                        | Type                    | Default         | Description                              |
| -------------------------- | ----------------------- | --------------- | ---------------------------------------- |
| `protocol`                 | string                  | `"mongodb"`     | URI protocol (`mongodb` / `mongodb+srv`) |
| `database`                 | string                  | `"input_core"`  | Database name                            |
| `username`                 | string (nullable)       | `null`          | Auth username                            |
| `password`                 | string (nullable)       | `null`          | Auth password                            |
| `authSource`               | string                  | `"admin"`       | Auth source database                     |
| `ssl`                      | bool                    | `true`          | Use TLS                                  |
| `replicaSet`               | string (nullable)       | `null`          | Replica set name                         |
| `appName`                  | string (nullable)       | `null`          | Application name                         |
| `hosts`                    | string array (nullable) | `null`          | Host list, e.g. `["host:27017"]`         |
| `connectTimeoutMs`         | number                  | `3000`          | Connection timeout                       |
| `serverSelectionTimeoutMs` | number                  | `5000`          | Server selection timeout                 |
| `collection`               | string                  | `"daily_stats"` | Collection name                          |

### Other top-level fields

| Key                  | Type   | Default                                    | Description                                                                     |
| -------------------- | ------ | ------------------------------------------ | ------------------------------------------------------------------------------- |
| `host`               | string | `"127.0.0.1"`                              | HTTP bind address (use `"0.0.0.0"` only with care — the API is then reachable from other machines; set `api_token`) |
| `port`               | number | `5000`                                     | HTTP server port                                                                |
| `api_token`          | string (nullable) | `null`                          | Optional shared secret for sensitive API routes (`Authorization: Bearer <token>` or `X-API-Token`) |
| `listener`           | string | `"rawinput"` (Windows)<br>`"rdev"` (other) | Input event backend                                                             |
| `update_mode`        | string | —                                          | Ignored legacy key; saves always replace the full day and no longer read it     |
| `save_interval_secs` | number | `60`                                       | Periodic DB save interval                                                       |
| `log`                | object | (see below)                                | Logging configuration                                                           |
| `activity_archive`   | object | `{enabled: false, keep_days: 180}`         | Optional lossless compression of old minute activity                            |
| `network`            | object | `{enabled: true}`                          | Daily network traffic sampling; set `network.enabled` to `false` to disable     |

### 可选历史活动压缩归档

在 exe 同级的 `config.json` 中增加 `"activity_archive": {"enabled": true, "keep_days": 180}` 可启用；默认关闭，旧配置无需修改。`keep_days` 实际限制为 1–36500 天。启用后每次成功保存最多压缩一个超过保留期的完整 UTC 日，gzip 数据保存在 `activity.sqlite` 中；压缩、写入归档与移除原始明细在同一事务中完成。原来的本地日期、应用和全部计数仍保留，报表与键鼠统计 JSON 备份会读取归档；导入或写入归档日期时，先在同一事务中还原该日，重复恢复不累加。再次关闭选项后已有归档仍可读取。

归档失败会保留原记录，状态 API 的 `activity_archive.status.error` 提供诊断，不会把已经成功保存的计数重复写入。归档没有新增空闲定时器。SQLite 释放的页用于后续写入复用，已有数据库文件不会立即缩小；本功能不自动执行 VACUUM。启用后需使用支持归档的版本查询历史，恢复键鼠统计 JSON 备份可以重新展开明细。

### 网络流量采样配置

`"network": {"enabled": false}` 可在 `config.json` 中关闭网卡采样（默认开启，旧配置无需修改）。关闭后网络流量页仍显示已保存的历史与网卡列表，但不再累计当天流量；重新开启并重启后从新的基线开始计数。网卡选择属于本机界面状态，保存在数据目录的 `network-settings.json`，不影响其他配置项。

### `database.sqlite.backup` fields

Backs the local SQLite database up to MongoDB on every write.

| Key             | Type   | Default       | Description                                                    |
| --------------- | ------ | ------------- | -------------------------------------------------------------- |
| `enable`        | bool   | `true`        | Enable MongoDB backup                                          |
| `target`        | string | `"mongodb"`   | Backup backend (only `"mongodb"` supported)                    |
| `sync_on_start` | bool   | `false`       | Full sync of all SQLite data to backup at startup              |
| `sync_mode`     | string | `"immediate"` | `"immediate"` or `"tick"`; both flush dirty dates on reconnect |

### `database.mongodb.fallback` fields

Local SQLite fallback used when MongoDB (as primary) is unreachable.

| Key         | Type   | Default             | Description                                                                                                   |
| ----------- | ------ | ------------------- | ------------------------------------------------------------------------------------------------------------- |
| `enable`    | bool   | `true`              | Enable SQLite fallback                                                                                        |
| `path`      | string | `"fallback.sqlite"` | Fallback database file                                                                                        |
| `table`     | string | `"daily_stats"`     | Fallback table name                                                                                           |
| `sync_mode` | string | `"immediate"`       | Sync fallback data back to primary on reconnect (`"tick"` is accepted for compatibility and behaves the same) |

### `database.mongodb.sync` fields (E2E encryption)

When `passphrase` is set, per-key and per-app data pushed to MongoDB is encrypted with AES-256-GCM (v4 envelopes using a per-vault random 16-byte PBKDF2 salt and 600,000 iterations by default); those collections only store ciphertext. The daily peak summary (`{collection}_summary`: `peak_kps`/`peak_cps`) is still stored in plaintext by design. If encryption is unavailable, `sync.passphrase` is whitespace-only, or the passphrase cannot derive a key, the backup backend refuses to start rather than falling back to plaintext.

| Key          | Type              | Default | Description                                                                                                                |
| ------------ | ----------------- | ------- | -------------------------------------------------------------------------------------------------------------------------- |
| `passphrase` | string (nullable) | `null`  | E2E encryption passphrase (null or empty string = explicit plaintext storage; whitespace-only values are rejected). Windows only. |
| `device_id`  | string (nullable) | auto    | Stable per-device id stored in the app data directory (`.device_id`), isolating each machine's data in a shared collection |

### `log` fields

| Key               | Type   | Default              | Description                                                                                        |
| ----------------- | ------ | -------------------- | -------------------------------------------------------------------------------------------------- |
| `level`           | string | `"info"`             | Log level (`trace`, `debug`, `info`, `warn`, `error`, `off`)                                       |
| `file`            | string | `"logs/monitor.log"` | Log file path relative to the portable `logs` directory (a leading `logs/` is accepted and not duplicated; absolute paths are kept as-is) |
| `rotation`        | string | `"daily"`            | Log rotation: `"minutely"`, `"hourly"`, `"daily"`, `"never"`                                       |
| `console`         | bool   | `true`               | Whether to also log to the terminal (controlled by `config.log.console`)                           |
| `retention_days`  | number | `30`                 | 保留本应用日志的最近天数                                                                           |
| `max_file_bytes`  | number | `10485760`           | 每个日志文件的轮换容量，默认 10 MiB                                                                 |
| `max_total_bytes` | number | `52428800`           | 本应用日志文件总容量，默认 50 MiB                                                                   |

日志在启动、实际写入及轮换时清理，只处理严格匹配本日志名称的普通文件。文件日志在 60 秒内合并相同 ERROR 的重复记录，首条立即保存，后续在到期、轮换或退出时记录抑制数量；不同错误完整保留，控制台照常输出。单条超大事件仍完整保存，或无法删除旧文件时，容量可能暂时超过限制。日志维护不新增轮询定时器。

运行期 panic 会写入数据目录下的 `db/crash.log`（便携模式为 exe 同级 `db/crash.log`，隔离验证模式为临时目录）；每条记录包含本地时间、线程名、panic 位置、消息与可用时的回溯，文件超过 256 KiB 时裁剪最旧记录、只保留最新内容。桌面端与兼容服务都会安装该 panic 记录器；GUI 运行期的其他错误写入解析后的日志文件（路径见状态接口的 `log_path`），而不是不可见的 stderr。

### `listener` values

| Value        | Platform | Keyboard                                                                   | Mouse                                                                     |
| ------------ | -------- | -------------------------------------------------------------------------- | ------------------------------------------------------------------------- |
| `"rawinput"` | Windows  | Raw Input (`WM_INPUT`) via hidden top-level window + `RIDEV_INPUTSINK`     | Raw Input (`WM_INPUT`) via hidden top-level window + `RIDEV_INPUTSINK`    |
| `"native"`   | Windows  | `WH_KEYBOARD_LL` hook                                                      | `WH_MOUSE_LL` hook                                                        |
| `"rdev"`     | All      | rdev `listen()`                                                            | rdev `listen()`                                                           |

The `rawinput` backend captures keyboard and mouse through the same hidden top-level window with `RIDEV_INPUTSINK`; it does not install a low-level keyboard hook or suppress legacy mouse messages. On non-Windows only `"rdev"` is available and selected automatically. Unknown values fall back to `"rdev"`.

## API Endpoints

| Method | Path                                                                           | Description                                                                                            |
| ------ | ------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------ |
| `GET`  | `/keycounts`                                                                   | Current in-memory counts as JSON `{"key": count, ...}`                                                 |
| `GET`  | `/history?start=YYYY-MM-DD&end=YYYY-MM-DD`                                     | Aggregated stats for a date range                                                                      |
| `GET`  | `/api/daily-totals?start=…&end=…`                                              | Per-day total keystrokes `[{date,total}]` (trend chart)                                                |
| `GET`  | `/api/daily-summary?start=…&end=…`                                             | Per-day peak KPS/CPS `[{date,peak_kps,peak_cps}]`                                                      |
| `GET`  | `/api/daily-app-stats?start=…&end=…`                                           | Per-app keys/clicks ranking `[{app,keys,clicks,total}]`                                                |
| `GET`  | `/api/network?start=…&end=…`                                                   | Daily upload/download totals, range/month/total sums, adapters and live speeds                         |
| `GET`  | `/events`                                                                      | SSE stream — pushes delta JSON on each key/button press; first event per connection is a full snapshot |
| `GET`  | `/api/export?format=nested\|flat&start=YYYY-MM-DD&end=YYYY-MM-DD&session=<id>` | Full database export as JSON (SSE progress via session)                                                |
| `GET`  | `/api/export/progress?session=<id>`                                            | Polling endpoint: `{"current":N,"total":M,"done":bool}`                                                |
| `GET`  | `/api/export/progress/stream?session=<id>`                                     | SSE stream of export progress for the given session                                                    |
| `POST` | `/api/import?mode=overwrite\|merge`                                            | Import JSON data from export format                                                                    |
| `GET`  | `/api/version`                                                                 | `{"version": "4.1.0", "name": "flowdesk"}`                                                             |

The server binds to `127.0.0.1` by default. Every request passes a header guard: the `Host` header must match the configured `host` (or a loopback alias, or any IP literal when bound to a wildcard address) on the configured `port`; any `Origin` header must be the same plain-HTTP origin, and `Sec-Fetch-Site: cross-site` / `same-site` requests are rejected with 403. Set `api_token` in `config.json` to require `Authorization: Bearer <token>` or `X-API-Token` on sensitive routes (`/api/export`, `/api/import`, `/events`, `/keycounts`, `/history`, `/api/daily-totals`, `/api/daily-summary`, `/api/daily-app-stats`, `/api/network` and export progress); missing or wrong tokens return 401. Binding to a non-loopback `host` is still allowed but prints a startup warning because the API becomes reachable from other machines; set `api_token` when doing so. `/api/import` accepts up to 100 MB; date-range routes validate `YYYY-MM-DD` parameters.

当 MongoDB 主库不可用、读请求改由本地 fallback 返回数据时，HTTP 响应会带有 `X-FlowDesk-Degraded: true` 头（`/history`、`/api/daily-totals`、`/api/daily-summary`、`/api/daily-app-stats`，以及 `/keycounts` 在加载 fallback 日基础统计时）；`/events` 会在对应计数事件前发送命名事件 `event: degraded` 与 `data: {"degraded":true}`。主库正常时这些标记不出现；导出接口在主库失败时仍直接返回错误，不返回部分数据。

### SSE format (`/events`)

```
data: {"a": 42, "enter": 7, "m_left": 3, ...}\n\n
```

The first event after a (re)connect is a full snapshot of all keys; subsequent
events carry only the keys whose count changed since the last push (delta).
Fires on every key/button/wheel event (only when at least one SSE client is
connected).

### Export / Import JSON format

兼容 HTTP API 支持以下两种旧日统计格式。它们不包含分钟活动明细，不能替代桌面端的键鼠统计 JSON 备份：

```json
{
  "backend": "sqlite",
  "exported_at": "2026-06-23T12:34:56",
  "records": {
    "2026-06-22": { "a": 100, "enter": 7 },
    "2026-06-23": { "a": 42, "m_left": 3 }
  }
}
```

Flat format (same structure, `records` is an array of `{date, key, count}` objects):

```json
{
  "backend": "sqlite",
  "exported_at": "2026-06-23T12:34:56",
  "records": [
    { "date": "2026-06-22", "key": "a", "count": 100 },
    { "date": "2026-06-22", "key": "enter", "count": 7 }
  ]
}
```

Import accepts both formats. Import modes: `"overwrite"` (replace existing records) or `"merge"` (add counts).

### Examples

```bash
curl http://localhost:5000/keycounts
curl "http://localhost:5000/history?start=2026-06-01&end=2026-06-22"
curl http://localhost:5000/api/export > backup.json
curl -X POST "http://localhost:5000/api/import?mode=merge" -d @backup.json -H "Content-Type: application/json"
```

## 数据持久化与发布

- 默认每 `save_interval_secs`（60 秒）保存日统计和分钟明细；桌面端“保存并退出”会等待保存成功，失败则提示并保留进程。
- 日统计沿用 SQLite 宽表及旧表兼容读取，或旧 MongoDB 后端；新增分钟活动明细位于独立本地 activity.sqlite，每日网络流量位于独立本地 network.sqlite。
- JSON 键鼠统计备份包含日键位、应用、峰值、分钟活动、前台时长及可选 `network` 每日流量字段，不包含待办清单、应用分类与偏好设置；恢复时暂停采集，覆盖导入按备份覆盖到的每个本地日期整日替换日统计、应用统计、前台时长、分钟活动与网络日流量（该日原有而备份未含的行也会移除），其他日期保持不变，重复恢复不累加。多个数据库的恢复不是跨库原子事务，失败可重试。
- 兼容 API 程序仍支持 Ctrl+C 保存退出；不要与桌面端同时采集同一份数据。
- Windows 发布使用 npm run dist，产出桌面 exe 和 NSIS 安装包。桌面端需要 WebView2 Runtime，安装包会处理缺失的 Runtime；前端随程序内嵌，无需部署网站。
- 发布使用本地两阶段脚本 `node scripts/release.mjs <version|patch|minor|major>`（只提交 12 个发布文件并打 tag，不 push、不本地打包，详见 [docs/RELEASE.md](docs/RELEASE.md)）：先 bump 版本并整理作为 Release 正文的 `RELEASE.md`，再次运行后提交 `chore(release): bump version to X.Y.Z` 并创建 annotated tag `vX.Y.Z`，随后手动先推分支再推 tag。CI 在收到 tag（或手动触发指定版本）后校验发布提交身份、版本锚点与 `RELEASE.md`，执行前端测试、Rust 工作区测试、Tauri 打包及原生 IPC 冒烟测试，把 exe、安装包与 SHA-256 校验值上传到 draft Release，全部成功后才公开为正式发布。

## 项目结构

```text
├── frontend/                 # React + TypeScript 六页工作台、液态玻璃与图表
│   ├── components/           # 面板、下拉、图表与前台可视化组件（components.tsx 为统一出口）
│   ├── service/              # IPC、演示数据与文件传输（service.ts 为统一出口）
│   ├── todos/ · meetings/    # 待办与会议的纯逻辑模块（todos.ts / meetings.ts 为统一出口）
│   └── App.tsx / TodoPage.tsx / TodoDetail.tsx / TodoMeetings.tsx  # 组合根与页面编排器
├── public/                   # 前端静态资源
├── src-tauri/                # Tauri 窗口、托盘、单实例与受限 IPC
│   └── src/
│       ├── main.rs           # 薄入口，声明模块并调用 app::run()
│       ├── app.rs            # 启动流程与 generate_handler! 命令注册
│       ├── commands/         # 按领域拆分的 #[tauri::command] 薄封装
│       └── tray.rs / windows.rs / placement.rs / reminders.rs / smoke.rs / ...
├── src/                      # 根 crate flowdesk：重导出各领域 crate 与兼容模块
│   ├── lib.rs                # 可复用 Rust 采集与数据库核心的重导出入口
│   ├── runtime.rs            # 桌面运行时门面；runtime/ 拆分启动、保存、报表、备份、导入、前台与网络
│   ├── main.rs               # 显式兼容 flowdesk-service 入口
│   ├── api.rs                # 旧 HTTP API 门面；api/ 拆分路由、查询、导出、SSE 与导入
│   ├── config.rs             # 配置结构与默认值（LogConfig 来自 flowdesk-log）
│   └── security.rs           # 本地 API 令牌与主机校验
├── logging/                  # flowdesk-log：日志宏、轮转、初始化与 panic 钩子
├── db/                       # flowdesk-db：Database 编排器（orchestrator/）与 sqlite/、mongodb/ 后端
├── todo/                     # flowdesk-todo：todo/、meeting/、todo_reminder/ 模块与测试
├── activity/                 # flowdesk-activity：analytics/、data/、activity_archive/
├── capture/                  # flowdesk-capture：listener/、foreground_time/、network_monitor/、app_monitor、categories
├── common/                   # 共享配置、键名映射与加密支持
├── rawinput/                 # Windows Raw Input 辅助库
├── tools/                    # key_viewer / mouse_bench / db_check
├── scripts/smoke-desktop.mjs  # 隔离数据库的真实 WebView2 IPC 验证
├── index.html                # Vite 入口（不再是旧单页应用）
├── start.bat                 # 优先启动 release 桌面程序，否则启动 Tauri dev
├── build-dist.bat            # 构建桌面程序与安装包
├── scripts/release.mjs       # 本地两阶段发布准备（不 push）；validate-release-version.mjs 校验 CI tag 身份
├── RELEASE.md                # 当前版本 GitHub Release 正文；docs/RELEASE.md 记录完整发布流程
├── .githooks/                # commit-msg 与 pre-commit 门禁（npm run hooks:install）
├── rust-toolchain.toml · .nvmrc  # Rust 1.101.0 / Node 24.19.0 工具链 pin
└── version                   # 4.1.0
```
