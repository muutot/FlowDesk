## [Unreleased]

- (desktop) 偏好设置新增「高级配置」页签，可直接查看与修改 `config.json` 的全部配置项（监听方式、保存周期、网络采样、活动归档、SQLite 与备份、MongoDB 连接、端到端加密同步、日志、兼容 API 服务）：保存前按启动规则校验（SQLite 表名合法性与保留字/`sqlite_` 前缀、路径合法性、枚举值、数值范围、日志大小关系、MongoDB 数据库名与主机项保留字符、只含空白的同步口令与 API 令牌等）并逐字段提示错误，以 `config.json.tmp` 原子替换写入，便携模式保持私有权限与相对路径不变；存在未完成的 `sync_journal.json` 时禁止修改数据库目标、备份/回退设置或同步设备标识（按日志记录的目标身份精确判断，不影响非活动字段）；若旧进程在切换目标后仍写入旧目标的同步日志，下次启动会将其备份为 `sync_journal.previous-target*.json` 后以新目标启动，避免启动被拒绝或丢失未同步记录；新增 `get_config` / `save_config` IPC 命令，所有修改需重启 FlowDesk 后生效。
- (ui) 网络流量页顶部合并为四列：移除第二排「今日/所选时段/本月/累计」汇总卡片，保留下载速度、上传速度与所选时段卡片，并将「累计」卡片移入第一排第四列；所选时段卡片标题跟随顶部日期选择显示对应标签（今天/本周/本月/近 7 天/近 30 天/自定义），数值直接取报表的所选时段合计并继续计入实时今日流量（超过一年的请求即使生效起点收缩到一年内也不会显示 0 B）。
- (database) 修复安全模式（E2E）下 MongoDB 主库镜像到本地 fallback 时写入跨设备聚合计数/应用统计、导致离线重启后再次快照双计的问题：`read_day_rows` 在安全模式下只读取当前 `device_id` 的按日快照，报表/导出仍使用跨设备聚合；补充多设备安全模式集成测试断言。
- (ui) 悬浮总览「网络流量」区块的所选时段下载、上传与合计三项改为沿整行左右分散对齐：首项贴左、末项贴右，不再整体左对齐而在右侧留空；窄宽度下仍可自动换行。
- (ui) 悬浮总览顶部时段栏在最小窗口宽度（400px）下保持单行不换行：时段按钮改用去掉「近」字的紧凑标签（7 天 / 30 天）并收窄最小宽度，右侧日期范围改为靠右对齐。
- (database) 修复 MongoDB 主库下合并导入（Merge）在远端部分日期已写入后失败、重试时会重复合并已提交日期的问题：远端导入失败现在区分是否可能已部分提交，若可能则保留导入日志中的待确认阶段并拒绝同签名自动 Merge，要求显式覆盖；导入日志新增跨重试稳定的导入标识，应用统计合并重试复用同一幂等键；本地校验失败仍可按 Merge 重试；补充 FakeBackend 回归测试。
- (database) 修复 SQLite 旧版日统计表迁移在同时含 `data` 列与宽列时直接 `DROP COLUMN` 导致 JSON 计数丢失且无备份的问题：统一改为事务内重建宽表，解析并按较大值合并 `data` JSON 计数后保留 `<table>_legacy_backup` 备份表；新增无索引 hybrid 表迁移回归测试。
- (runtime) 修复导入与网络流量导入在获取全局操作锁之前就修改暂停状态、写导入日志并执行 flush 的竞态：现在统一先持有 `operation` 锁，再读取/写入导入日志、暂停采集、执行内部 flush 和数据库/存储替换，并让暂停/恢复切换同样等待该锁；补充并发导入、网络导入与暂停切换的回归测试。
- (desktop) 托盘左键点击支持在偏好设置 → 启动与系统配置：可分别开启「托盘左键单击打开悬浮总览」（默认开启）与「托盘左键双击打开主界面」（默认关闭），设置保存在数据目录的 `tray-settings.json`；两项同时开启时单击等待系统双击间隔后触发，双击取消待处理单击并吞掉 Windows 的尾部释放事件，右键与菜单操作取消待处理的单击；新增 `get_tray_settings` / `set_tray_settings` IPC 命令，托盘点击由事件驱动的独立线程串行处理，空闲时不轮询。
- (runtime) 修复退出保存第二次 flush 失败后 save loop 与前台采样已停止但应用继续运行的问题：仅在最终 flush 成功后才停用前台采样标记并在停止后再次结算，失败时恢复暂停状态、唤醒网络采样并重启 save loop（若此前存在），避免半拆解状态；补充第二次 flush 失败的回归测试。
- (network) 修复网络流量跨日切换与导入时丢失已存日流量的问题：时钟回退或回到旧日期时先从 `network.sqlite` 读取目标日已存总量并与未刷新的 parked 行合并作为基准，避免用仅含新日增量的总量覆盖历史字节；导入备份时在同一个 SQLite 事务内先落库未刷新的内存行，再执行 Merge/Overwrite 并返回今日行，Overwrite 仍只替换备份中出现的日期，失败时保留 pending 行且导入错误路径会唤醒网络采样；补充回退/前进跨日与脏引擎导入回归测试。
- (runtime) 修复暂停采集时前台应用采样仍持续记录的问题：Sampler 新增共享暂停谓词与 sync_pause_at，进入暂停在暂停时刻封口当前会话、暂停期间焦点/定时事件不记录也不新开，恢复时从恢复时刻开启当前应用且不回溯暂停区间；Runtime 的 set_paused/toggle_paused、导入/网络导入及停止失败恢复在暂停转换点同步前台采样，启动时先创建共享数据锁再构造 Sampler；补充 capture 与 runtime 回归测试。
- (todos) 修复待办清单每次变更都在持有内存列表锁时全量序列化并重写整表的问题：新增提交锁串行化「读取—决定—持久化—安装」流程，构建下一份列表后立即释放列表锁，在提交锁下于锁外完成 JSON 序列化与原子替换写盘，成功后再短暂加锁安装并通知订阅者，写入或快照失败时内存、磁盘与订阅者保持一致；待办读取与提醒调度不再被整表写盘阻塞，补充并发创建/更新、写入失败与快照失败回归测试。
- (ui) 修复待办详情未保存的修改可因上一条/下一条、父项/子项、关联会议跳转或关闭（X、Escape、背景点击）而静默丢失的问题：详情新增统一离开守卫，写入中一律阻止，干净草稿直接离开，存在未保存修改时通过确认框提示后再放弃；方向键导航也改用同一守卫，详情浮层背景关闭通过组件句柄走同一关闭路径，并补充离开守卫单元测试与接线断言。
- (ui) 修复从待办详情打开有子项删除确认时，确认框渲染在被详情遮罩设为 inert/aria-hidden 的 #root 子树内、读屏不可见且缺少共享模态焦点管理的问题：删除确认改为复用 TodoModal 挂到 body 的共享弹层（焦点陷阱、焦点归还、Escape 与背景取消一致），并为共享弹层添加 data-modal-layer 标记，详情据此在任意弹层打开时忽略 Escape/方向键；更新弹层接线与焦点契约测试。
- (runtime) 修复输入活跃时每 1.2 秒刷新报告都会重复执行数据库日期 distinct 与活动归档范围扫描的问题：按日期范围、持久化版本与连接健康状态缓存持久化有效起始日期和活动最早日期，实时输入仅扫描内存中的非零日期而不再克隆整日计数/活动映射，内存数据变更（flush/导入/跨日回退）会使缓存失效；补充 FakeBackend 读取计数与实时叠加回归测试。
- (database) 修复开启 `sync_on_start` 时首次备份同步按日期串行执行 3–4 次远程往返、每次启动都全量重推并阻塞启动的问题：远端备份改走一次批量行读取与后端批量/并发快照写入（安全模式先统一加密，再以有界 32 并发分三段写入，SQLite 本地行读取改为 4 次范围查询）；新增绑定主库+备份目标的按日内容指纹水位 `backup_sync_watermark.json`，主库内容与目标未变化时二次启动跳过远端写入，只重推新增或变化的日期；保留首次失败快速失败并排队全部当前日期的语义；补充 FakeBackend 批量计数/水位复用与安全模式并发有界回归测试。
- (runtime) 修复退出时前台时长与网络流量最终结算失败仅记录警告并继续退出、导致最后前台尾段与未刷新的网络行丢失的问题：在拆除循环前先结算前台会话，最终阶段收集前台/网络结算错误，任一失败都将退出标记为可恢复错误并恢复暂停状态、前台/网络采样标记与网络采样线程（必要时重启保存循环），等待用户重试退出；重试保持幂等且不会重复结算；补充前台结算失败后恢复并只封口一次、网络结算失败后保留待刷行并在重试退出时落库的回归测试。
- (database) 修复 MongoDB 主库离线写入队列的同步日志失败与重放乱序问题：离线写入进入本地回退并写入待重放队列时，若 `sync_journal.json` 持久化失败现在向保存调用方返回错误而不确认该批数据，保留内存队列与回退数据等待重试；重放已应用成功但缩短队列持久化失败时不再把已应用操作插回队首，避免后续重复应用增量/合并操作或覆盖新写入；主库恢复后新的直接写入会先尝试排空待重放队列，仍有积压时写入本地回退保持顺序；补充日志写入失败重试、写入不回退新主库状态与既有日志恢复回归测试。
- (database) 修复 SQLite 主库 + MongoDB 备份模式下，导入前备份存在未同步的脏日期时直接重放导入增量、随后清除脏标记导致备份与主库永久分叉的问题：远端备份镜像改为读取主库最终全天状态并以幂等整日快照写入（计数、峰值与应用统计一并覆盖），备份不可用或写入失败时保留日期待重连补偿；补充陈旧备份合并导入与备份镜像失败保持脏标记的回归测试。
- (runtime) 修复导入备份成功替换内存快照后未通知变更订阅者，导致悬浮总览、桌面其他窗口与 SSE 事件在下次输入/保存/刷新前保持旧统计的问题；导入与网络流量导入的失败路径及首次落盘失败路径现在同样通知订阅者并唤醒网络采样，网络导入失败时先恢复暂停状态再传播错误；补充导入成功/失败通知与唤醒、网络导入失败恢复暂停的回归测试。
- (api) 修复 MongoDB 主库不可用、兼容 API 读请求回退本地 fallback 数据时静默返回 200、调用方无法区分完整与部分数据的问题：`/history`、`/api/daily-totals`、`/api/daily-summary`、`/api/daily-app-stats` 在回退读取时携带 `X-FlowDesk-Degraded: true` 响应头，`/keycounts` 在加载 fallback 日基础统计时同样标记，`/events` 在对应计数前发送 `event: degraded` 事件；数据库 checked 读取新增逐次返回降级状态而不依赖全局标记；README 补充说明；补充降级回退响应头与 keycounts/SSE 降级事件回归测试。
- (database) 修复 MongoDB 连接 URI 构造与客户端初始化问题：`build_uri` 对 `replicaSet`/`authSource`/`appName` 进行百分号编码并结构化追加一次超时参数，避免取值包含保留字符或 `connectTimeoutMS=` 文本时破坏 URI 或重复参数；URI 解析失败时不再安装指向 `127.0.0.1:1` 的假客户端，`ensure_ready`/`try_ping` 直接返回明确的配置解析错误；补充 URI 编码与非法 URI 离线回归测试。
- (runtime) 修复导入完成日志删除失败仅记录警告、下次同签名同模式导入被当作已完成而静默无操作的问题：`clear_import_journal` 先删除磁盘日志再清除内存标记并返回错误，导入在数据交换后若清除失败会向调用方报错（保留日志与内存记录以便重试），重试成功后日志被移除且不会重复应用已完成阶段；补充删除失败、重试与覆盖导入的回归测试。
- (todos) 修复截止日期校验接受 `2026-1-5`、`+2026-01-05` 等非规范写法、加载修复只处理计划日期的问题：`clean_due_date` 与计划日期统一校验 10 位 `YYYY-MM-DD` 形状，加载时对可解析的非规范截止/计划日期规范化为标准格式并去除首尾空白，无法解析的值仍交由导入校验拒绝；补充创建拒绝与旧文件加载修复回归测试。
- (todos) 修复待办导入只校验清洗结果、未写回规范化值的问题：导入现在将裁剪后的标题/备注/进展、去重去空白后的标签（先清洗再校验数量上限）、规范化重复规则与 `HH:MM:SS` 截止时间、`0` 时长转空以及规范化日期写回条目，加载文件时也先裁剪重复规则，避免 `" daily "` 等值导致重复完成静默失效；补充导入规范化与重复生成的回归测试。
- (runtime) 修复日期入口仅用宽松解析、接受 `2026-1-5`、`+2026-01-05` 等非规范写法并直接用于字符串范围查询或存档校验的问题：新增共享 `flowdesk_common::date::parse_canonical_date` 严格校验 10 位 `YYYY-MM-DD` 与有效日历日期，API 日期参数在查询前返回 400，备份导入、活动归档、前台与网络流量记录统一使用同一校验，SQLite/MongoDB 导入继续复用；补充共享解析、API 400 与各导入入口拒绝的回归测试。
- (todos) 修复加载含悬空 parent_id 的待办文件后健康检查正常但创建/更新持续报父项不存在、清理也无法自愈的问题：加载时统一将父项不存在的行提升为顶层并清除排序槽，后续写入恢复正常且会持久化修复；导入仍严格拒绝悬空父项；补充损坏文件加载后可写的回归测试。
- (todos) 修复「移到顶层」配额把已归档顶层条目也计入、导致前端在未达到 500 条活跃顶层时提前禁用移动的问题：待办摘要新增 `top_level`（仅统计未归档顶层条目），父子选择器与拖拽校验改用后端提供的该值，归档根不再占用配额；补充摘要字段与归档根场景的前端回归测试。
- (ui) 修复会议编辑弹窗与「添加关联待办」弹窗未接入共享模态焦点契约的问题：两个弹窗现在使用焦点陷阱、背景 inert/aria-hidden 并在关闭时恢复触发按钮焦点，会议删除确认组展开/取消时自动移动焦点，关联待办选择器通过独立焦点挂载组件复用同一 hook；补充接线回归测试。
- (ui) 修复日期与日期时间弹层的焦点与定位问题：日历与时间弹层作为独立焦点域捕获 Tab/Shift+Tab，关闭或选择日期后焦点回到触发按钮，日期弹层切换年份/月份面板时把焦点迁移到新面板的选中或首个可用按钮，时间与日期选择不再把焦点丢到页面；日期时间弹层监听窗口缩放时改用当前打开侧（日期或时间）的触发按钮定位，不再沿用初始闭包；补充焦点陷阱与接线回归测试。
- (ui) 修复前台时长读取失败时清空上次数据且只显示「暂无前台占用记录」的问题：仪表盘 hook 新增 `foregroundError` / `foregroundLoading` 状态，调度失败时保留上次成功报表并记录错误、成功时清除错误、切换时段或面板模式时重置并在显式刷新时进入加载态；前台时长页区分加载中、错误（带重试）与空状态，保留上次数据并在顶部提示刷新失败；补充 hook 接线、调度失败重试与页面错误/加载/空态渲染回归测试。
- (network) 修复网络流量报表在自定义请求超过一年、但生效起点（范围内最早有流量日期）与结束日相距不超过 366 天时仍返回空每日行的问题：`over_year` 改为按生效起点计算，与键鼠报表及前端 `isOverOneYear(report.start, report.end)` 判定一致，期间图表、每日明细与区间合计恢复正常，生效跨度超过一年仍只返回汇总；补充生效起点收缩与仍超一年的后端测试及前端生效范围每日行渲染回归测试。
- (todos) 修复旧版「我的今天」迁移成功写入计划日期后，后续 reload 失败（或迁移写入本身失败）导致 `legacyPending` 永久为真、reconcile 门禁不再解除也不重试的问题：待办数据加载在每次 `listPlannedTodos` 成功后递增令牌并传入我的今天 hook，迁移写入失败会在后续计划列表加载成功时重试，迁移成功后的跟进 reload 失败则等待下一次成功的计划列表加载后再解除门禁，避免用陈旧计划列表裁剪旧版顺序与重点；补充迁移/跟进相位纯函数与接线回归测试。
- (activity) 修复活动报告聚合对导入的合法大计数（例如多行各 `i64::MAX`）做未检查 `u64` 加法、在调试构建 panic 且发布构建回绕的问题：分钟/小时/每日/应用/会话及各分段合并的计数累加统一改为饱和加法，`Bucket::merge` 与排序键合计同样饱和；补充包含持久行、待处理叠加、兼容汇总路径的大计数聚合不溢出回归测试。
- (capture) 修复前台采样在跨过 180 秒空闲阈值后、下一次 5 秒 tick 之前恢复输入或切换焦点时，把整段空闲尾部（可达数分钟）计入前台时长的问题：tick 与焦点路径在封口前同时用 `last_active` 检查与本次事件隐含的最后输入时刻的间隔，超阈值时在真实最后输入时刻封口并丢弃空闲尾部，仅在空闲宽限未过期时重开新会话；补充恢复输入、切换应用与同应用焦点三条回归测试。
- (capture) 修复前台采样在睡眠/休眠唤醒后尚未等到首个 5 秒 tick 就退出、关机或导入备份时，把整段睡眠间隔计入前台时长的问题：抽取与 tick/焦点路径一致的 `SLEEP_GAP_SECS` 截断规则，用于 `finish_at` 与 `import_at` 封口，并在 `finish_at` 后清空 `prev_tick`；补充唤醒后退出、唤醒后导入及无上一步 tick 三条回归测试。
- (capture) 修复前台采样在空会话（启动初始化、备份导入后或空闲关闭后）的首个 tick 将新会话起点回溯到 `last_input`、把采样器尚未观察或导入前的时间计入当前应用的问题：仅当已有打开会话时才回溯未提交的空闲尾部，空会话从当前 tick 开始计；补充启动首 tick 与导入后首 tick 两条回归测试。
- (capture) 修复前台监视器把订阅者（前台时长 SQLite 写入）阻塞在唯一焦点解析线程上的问题：解析线程现在只解析句柄并同步更新当前应用缓存，再把订阅回调按序投递到独立订阅工作线程，慢写不再拖住后续焦点解析与当前应用更新；焦点事件在入口即采样空闲秒数并随事件传递，避免排队后把空闲时间算错；Hook 到解析线程的有界队列满时改为丢弃最旧待处理事件，确保最新焦点事件不被丢弃、缓存最终收敛；补充慢订阅不阻塞缓存更新、队列溢出保留最新事件、入口空闲时刻传递、写锁阻塞下 80 个焦点事件按序封口等回归测试。
- (api/db) 修复导出会话在客户端断连（处理器 future 被丢弃）时永不完成、进度 SSE 永久挂起并泄漏会话，以及导出任务在后台继续占住数据库锁的问题：导出处理器改用 RAII 完成守卫，在成功、失败与 future 丢弃路径统一取消导出并发布终态哨兵；`ExportProgress` 增加可协作取消标记与原子终态写入，SQLite/MongoDB/安全导出循环在行/文档边界检查取消并尽快返回；会话条目增加唯一令牌与创建时间，旧导出完成不会把复用同一 session 的新会话标记为完成，并设置活动会话兜底过期；补充断连取消并释放锁、SSE 正常终止、会话 ID 复用、数据库层取消提前停止等回归测试。
- (desktop) 修复主窗口在启动早期（数据库/单实例初始化前）就被 Tauri 自动创建、创建失败或 WebView2 不可用时会直接 panic 的问题：`tauri.conf.json` 为主窗口设置 `create: false`，改为启动成功后再按模式手动创建/显示（托盘模式不创建，非交互冒烟创建隐藏窗口）；`--notify-test` 的上下文同时关闭全部窗口自动创建，避免为通知测试额外构建隐藏 WebView2；补充配置与窗口创建辅助函数单测。
- (ci) 新增 Tauri 前端包与 Rust crate 主次版本一致性校验脚本：`scripts/check-tauri-versions.mjs` 对比 `package-lock.json` 中 `@tauri-apps/api`、CLI、dialog/fs 插件与 `Cargo.lock` 中对应 `tauri*` 的 major.minor，避免 Dependabot 单独升级 npm 侧导致 Tauri 构建报版本不匹配；已接入 `npm run check` 与 CI，并补充当前仓库通过、次版本漂移、缺失包等单测。
- (frontend) 修复 `frontend/styles.css` 中无效 CSS 值（`.insight-main`/`.connection-icon` 多余的 `)`、浅色 `box-shadow` 尾逗号、多组背景光球缺少 `radial-gradient()` 前缀），清理 17 个已无任何引用的浮动窗口死选择器；新增基于 css-tree 的 `scripts/check-css.mjs` 校验 CSS 语法、括号配平和声明尾逗号并接入 `npm run check`，补充预修复失败/修复后通过、仓库样式通过及 CLI 失败用例。
- (frontend) 优化待办工作台与列表渲染热路径：`TodoWorkbench` 的统计、树、根统计与到期分桶按 items 与分钟桶记忆化，拖动开始时一次缓存行矩形并在 pointermove 中用 `requestAnimationFrame` 合并（释放前刷新最后一次移动），`useTodoListModel` 记忆化 stats/detailNav，`TodoPage` 用 `useCallback` 稳定 `onReorder`；补充行矩形缓存等价性测试与记忆化/rAF/回调稳定性源码断言。
- (runtime) 修复报告持久化缓存按全局持久化版本整体失效、每次保存都重扫当前与上一周期全部历史且扫描活动期间仍持有数据库锁的问题：`persisted_period` 先释放数据库锁再调用 `persisted_base`，新增按本地日期记录的持久化变更与单日统计缓存，保存只刷新实际写入日期的统计/应用/峰值并从每日原始活动缓存重建范围汇总，上一周期与未变日期缓存保持有效；`ActivityStore` 新增按本地日期缓存的原始分钟汇总并在 flush/归档/导入及跨时区重水化时精确失效；补充单日保存仅重读变更日、冷重建等价与阻塞活动扫描时数据库锁可获取的回归测试。
- (runtime) 修复超过一年的长范围报告缓存仍保留整段每日计数/应用/峰值映射和活动每日明细、内存随历史天数线性增长的问题：长范围缓存改为仅保留聚合标量与实时叠加日期所需的每日映射，清理活动日明细，并按实时叠加日期集合校验与增量更新缓存；同时让报告中的计数对象与并列应用排序保持确定；补充长范围聚合缓存保留实时叠加且与冷重建一致的回归测试。
- (runtime) 修复报告响应每次实时刷新都把已缓存的上一周期 JSON 整棵深拷贝一遍的问题：报告响应改为共享 `Arc` 当前/上一周期数据的可序列化结构体，IPC 直接按引用序列化，上一周期缓存命中时不再复制；补充缓存命中时上一周期指针复用且序列化结果一致的回归测试。
- (ui) 修复网络流量页每秒实时更新都会重算整段日期序列、图表点与每日明细并触发后端无变化通知的问题：历史序列与明细只随报告/时段缓存，今日实时值通过纯叠加函数只替换当日行或图表点，未变化时复用原数组与对象，趋势面板拆为 `memo` 组件避免实时速率刷新连带重渲染；采样器推送到 watch/IPC 的实时快照在速率、总量与状态均未变化时忽略 `at_ms` 仅静默刷新时间戳而不通知订阅者；补充叠加复用与空闲 tick 不通知的回归测试。
- (ui) 修复网络流量请求失败时保留上一次成功或演示报告、导致页面继续显示旧实时状态/网卡控件与演示数据的问题：网络报告请求状态抽为纯状态转换，失败时清空报告并显示错误，切换演示/实时或日期范围时立即隐藏旧键数据并忽略迟到响应；网络流量页与总览卡片在存在错误时忽略旧报告并展示错误/重试（页头状态显示读取失败），不再把旧数据当作实时结果；补充失败清空报告、演示切实时被拒绝不显示演示数据及旧报告加错误隐藏控件的回归测试。
- (ui) 修复提前提醒与时长输入仅含空白时分别被存为 0 秒/0 分钟（跟随全局被改成到期时提醒、未改字段被标记修改）的问题：`leadToSeconds` 先去除首尾空白再判空与转数字，`buildTodoPatch` 对时长先 trim 后判空，待办详情提前提醒校验改用共享 `validateLeadDraft` 去除重复的内联校验；补充空白换算、空白补丁不产生脏修改、会议提前提醒为 null 的回归测试与详情接线断言。
- (database) 修复 SQLite 主库重连时本地读取失败被误记为远端备份故障、触发远端熔断并推迟备份重试的问题：批量同步先单独读取本地行，读取失败只把待同步日期放回队列并保持降级状态，只有远端备份 `ensure_ready` / `upsert_day_snapshots` 失败才累计远端失败；补充本地读取失败不增加远端失败计数且恢复后可正常同步的回归测试。
- (network) 修复网络流量网卡选择设置直接覆盖写入 `network-settings.json`、写入中途崩溃或断电可能留下截断 JSON 并静默回退到自动选择的问题：改为写入同目录 `.tmp` 文件并 `sync_all` 后原子重命名替换，写入或重命名失败时清理临时文件并保留原设置；补充往返保存、无残留临时文件、写入失败保留旧文件及缺失/损坏配置回退自动的回归测试。
- (todos) 修复待办文件损坏隔离始终写入固定 `todos.json.bad`、第二次损坏覆盖先前保留副本的问题：待办与会议共用不覆盖已有副本的隔离辅助函数，优先使用 `.bad`，已被普通文件占用时顺延到 `.bad.1`–`.bad.999`，`.bad` 为目录或无法改名时保持只读并保留原文件；补充连续损坏保留两份副本且健康信息指向新路径的回归测试。
- (todos) 修复会议开始时间落在夏令时春季跳变空洞时，提醒按顺延后的真实时刻触发但正文仍显示不存在的配置时间（如 02:30–03:30）的问题：时钟解析同时返回真实时刻与顺延后的本地墙钟时间，会议提醒正文的时段按解析后的开始时间计算，跳变日 02:30 显示为 03:30–04:30，回拨日仍取较早实例并显示 01:30–02:30；补充两类 DST 边界的正文回归断言。
- (todos) 修复提醒调度每次唤醒都重复解析全部待办截止时间与会议重复系列、并在已触发集合查询时分配字符串键的问题：每次唤醒先构建一次共享的已解析调度（待办截止时间、会议 `MeetingSeries` 及按日期缓存的会议开始时间），触发提醒与计算下次唤醒复用同一份结果；`FiredSet` 改为按 ID 分组的时刻集合，查询不再分配；补充计数时钟验证待办与会议只解析一次、查询无副作用、2000 条待办耗时上限及原有唤醒/重启用不重放测试。

## [4.0.2]

- (ui) 趋势分析与总览页说明分钟明细的覆盖范围并修复「输入结构」图例色点：所选时段早于分钟明细开始记录的日期时，指标卡下方提示分钟明细起点与两类统计各自的日期范围（时段完全早于分钟明细时 24 小时分布改为占位说明），24 小时分布图例与面板标签标注「分钟明细 YYYY-MM-DD 起」，输入活跃时长的说明补充分钟明细起点；「输入结构」图例色点改用与环形图一致的 gold/mint/blue 色块（原类名在重构中被移除，色点不显示）。
- (ui) 网络流量页「网卡选择」面板的当前策略与「切换网卡」下拉不再单独占一行，而是移入面板标题行右侧与「网卡选择」标题共行（控件相对两行标题块垂直居中；面板宽度不足或网卡名称过长时整组自动换行到标题下方并保持右对齐，不会挤压标题）。
- (ui) 前台时长页「最常占用应用」不再显示归入内置「其它」（No Kind）分类的应用，序号按剩余应用连续排列，标题旁说明注明该规则；全部应用都属「其它」时提示已按规则隐藏而不是没有记录。「最常占用分类」的「其它」行保留时长占比但不可筛选，悬停或键盘聚焦时说明原因。
- (todos) 新建待办默认开启「手动完成」：通过「新增」弹窗或详情「子项」页签新建的条目默认要求手动勾选完成，子项全部完成后不再自动完成父项（详情页开关显示为开启，可随时关闭恢复自动完成）；`create_todo` 省略 `manual_complete` 时沿用新默认、显式传 `false` 仍可关闭；旧文件与已有条目的设置保持不变，浏览器演示模式、冒烟测试与文档同步。
- (build) 对齐 Tauri 前端包与 Rust crate 版本：将 `@tauri-apps/api` 恢复到 2.12.5、`@tauri-apps/plugin-fs` 与 `@tauri-apps/plugin-dialog` 恢复到与 Rust crate（tauri 2.12.7、tauri-plugin-fs 2.7.1、tauri-plugin-dialog 2.8.4）相同的次版本，修复发布构建因 Tauri 前端包与 Rust crate 版本不匹配（version mismatched Tauri packages）而失败、无法生成安装包的问题。

## [4.0.0]

- (meetings) 会议提醒支持按会议系列单独设置提前时间：编辑弹窗「基本信息」可用秒/分钟/小时/天填写（留空跟随全局，0 秒表示仅在开始时提醒，最多 1 天），作用于该系列每次发生；调度在提前时刻与开始时按会议级覆盖提醒，meetings.json schema 升至 v4（新增可选 `reminder_lead_seconds`，读取 v3 保留原有日程内容并默认跟随全局，写入时升级）。
- (runtime) 统计时段不再限制最多 366 天：自定义日期范围可查询任意长度（仍校验合法 YYYY-MM-DD 日期、开始不晚于结束；界面另限制结束不晚于今天），键鼠报表、前台时长、网络流量与本地 API 都接受长区间。实际生效起点取所选开始日与查询范围内最早有数据日期中较晚者（范围内无数据时保持所选开始日），键鼠报表与网络流量报表都自动收缩到有数据的部分；生效时段在 366 天及以内时继续与前一等长时段比较；超过一年（367 天及以上）不再计算前一时段，也不再生成任何每日序列（不补齐空白日期、不逐日返回），只返回汇总数据与键位次数，CSV 导出跳过每日部分。总览、趋势分析与悬浮总览改为提示不显示趋势图，网络流量页隐藏每日流量趋势图与每日明细并提示仅显示汇总数据（所选时段合计仍按生效范围计算）；演示数据同样按数据窗口收缩并支持长区间，移除网络流量补日与演示数据的固定天数截断上限。
- (reminders) 会议开始也会触发桌面提醒：与待办共用全局开关和提前分钟数（5–120），在每次会议开始前和开始时各通知一次，通知包含会议时间范围与当天地点；每天/每周/每月及带结束日期的周期会议按日历规则逐次提醒，修改会议会立即唤醒调度，关闭提醒时不读取会议列表，重启或重新开启后不补发已错过的会议时刻。
- (network) 偏好设置「数据备份」新增网络流量导入与导出（网络流量页「每日明细」不再放导入按钮）：导入 TrafficMonitor 的 `history_traffic.dat` 前先预览天数、日期范围与上下行合计，确认后才写入；按 `YYYY/MM/DD 上传/下载` 行解析并以 KB（1024 字节）换算，旧版单值行按下载计、同一天多行相加、无法解析/全零/晚于今天的行忽略；只替换文件中出现日期的 FlowDesk 每日流量，其余日期保持不变，导入前暂停采集并落盘，写入后重载今日累计并重建基线。导出可选 TrafficMonitor 兼容的 `history_traffic.dat`（`lines: "N"` 头、按日期倒序、字节按 KB 向下取整并省略不足 1 KB 的日期）或精确字节数的 CSV（`date,up_bytes,down_bytes`），均包含尚未落盘的今日数据；新增 `preview_traffic_monitor_import`、`import_traffic_monitor_history` 与 `export_network_traffic` IPC 命令。
- (ui) 修复下拉选择框（含网络流量页「切换网卡」）长选项撑宽菜单网格后被横向滚动裁切的问题：菜单与列表改用 `minmax(0, 1fr)` 轨道，选项文字移入可省略的 `.app-sort-label`；网卡下拉菜单最小宽度提高到 320px 并按窗口宽度夹取，首行选项与搜索框不再被裁掉。
- (ui) 悬浮总览网络流量区块与其他分区对齐：去掉残留的卡片内边距并补齐顶部分隔线；下载、上传与合计改为跟随顶部今天/本周/本月/近 7 天/近 30 天时段显示所选区间流量，当日尚未落库时实时流量也计入区间合计。
- (refactor) 前端 `TodoPage.tsx` 进一步收敛为约 450 行的组合根：页签栏、演示提示与存储健康/错误横幅移入 `TodoPageHeader.tsx`，清单面板与工具栏移入 `TodoListPanel.tsx`，嵌套树与列表行渲染移入 `TodoListTree.tsx`，根层弹窗挂载移入 `TodoPageDialogs.tsx`，子项显示偏好与展开状态移入 `useTodoChildView.ts`，行内编辑与完成/我的今天/删除动作移入 `useTodoRowActions.tsx`；状态归属、弹窗挂载顺序与交互行为保持不变，源码断言测试同步 `todoPageSource` 组合顺序与所属模块。
- (refactor) 前端纯逻辑模块 `todos.ts` 与 `meetings.ts` 变为统一重导出出口，实现按职责移入 `frontend/todos/`（模型、校验、日期、列表、树、父项、统计、格式化、草稿、周回顾）与 `frontend/meetings/`（模型、日期、校验、单次内容、草稿、关联、周期、日历、格式化）；导出名与行为保持不变，源码断言测试改读模块合并文本。
- (refactor) 前端 `TodoMeetings.tsx` 收敛为约 540 行的会议日历编排器：会议编辑弹窗移入 `MeetingEditor.tsx`（草稿、待办选择与页签状态仍由编辑层持有），编辑模型与纯草稿更新移入 `meetingEditorModel.ts`，类型图标移入 `MeetingKindIcon.tsx`，单次上下文与提醒、基本信息/关联待办/会议总结/周期与预览四个页签面板以及待办选择弹窗移入独立组件；源码断言测试改读 `todoMeetingsSource` 组合源或所属模块。
- (refactor) 前端 `TodoDetail.tsx` 收敛为约 760 行的详情编排器：详情/子项/进展/会议四个页签面板移入独立组件，子项编辑、子项排序、进展编辑与会议关联逻辑移入独立 hook，进展编辑目标解析移入 `todoProgressEdit.ts`，会议选择器与焦点圈闭移入 `TodoMeetingPicker.tsx`；草稿与页签状态仍由详情层持有，交互行为保持不变，源码断言测试改读 `todoDetailSource` 组合源或所属模块。
- (refactor) 前端 `TodoPage.tsx` 收敛为约 1100 行的组合根：列表行、详情遮罩/弹窗、删除确认、新建/筛选/周回顾弹窗移入独立组件，数据加载、详情控制器、列表模型、拖动、我的今天、筛选、新建、周回顾与快捷键逻辑移入独立 hook；状态归属与交互行为保持不变，源码断言测试改读 `todoPageSource` 组合源或所属模块。
- (refactor) 前端 `App.tsx` 收敛为约 500 行的组合根：导航、冒烟脚本、窗口命令、环境/偏好/区间/前台视图/报表分析/应用视图/桌面设置/错误事件等逻辑移入独立 hook 与纯模块，设置各分区、六个仪表盘页面、侧边栏、窗口角落工具、标题、区间栏与弹窗移入独立组件；状态归属与调用顺序保持不变，源码断言测试改读按原布局拼接的 `appSource` 组合源或所属模块。
- (refactor) 前端 `service.ts` 变为统一重导出出口，实现按领域移入 `frontend/service/`（运行时与演示开关、报表与状态、网络、分类、图标缓存、文件、设置、待办与演示待办、导入导出、会议、存储健康）；保持全部导出名、演示数据与 IPC 调用不变，源码断言测试改读对应模块或模块合并文本。
- (refactor) 拆分 Rust 与前端大文件为按职责划分的模块：`flowdesk-todo` 的 `todo/`、`meeting/`、`todo_reminder/`，`flowdesk-db` 的 `orchestrator/`、`sqlite/`、`mongodb/`，`flowdesk-activity` 的 `analytics/`、`data/`、`activity_archive/`，`flowdesk-capture` 的 `foreground_time/`、`network_monitor/`，`flowdesk-log` 的轮转/初始化/panic 模块，根 crate 的 `runtime/`、`api/`，以及 `src-tauri/src/` 的 `app.rs`、`commands/`、`tray.rs`、`windows.rs` 等；前端 `components.tsx` 变为统一出口，实现移入 `frontend/components/`；公开路径、命令名与行为保持不变，相关源码断言测试改读模块树，README/DEVELOPMENT 同步结构说明。
- (refactor) Rust 工作区按领域拆分为独立 crate：`flowdesk-log`（日志宏、轮转、panic 钩子与 `LogConfig`）、`flowdesk-db`（SQLite/MongoDB 后端、同步日志与写入探测）、`flowdesk-todo`（待办/会议/提醒）、`flowdesk-activity`（活动模型、分钟分析与归档）、`flowdesk-capture`（键鼠监听、前台时长、分类与网络采样）；根 `flowdesk` 仅保留 `runtime`/`api`/`config`/`security` 并以原有 `flowdesk::*` 路径重导出各领域模块，新增 `test-support` 特性承载跨 crate 测试钩子，`npm run test:rust` 改为 `cargo test --workspace`。
- (todos) 「我的今天」改为随条目保存计划日期，不再把成员列表放在 localStorage：待办 schema 升级到 v10，新增 `planned_date`（`YYYY-MM-DD`，可为空；`todos.json`、导入/导出与演示数据同步，旧 v1–v9 文件读取为未计划，下一次写入落盘为 v10）；「加入今天」「移出今天」「保存并加入我的今天」直接设置或清除条目的 `planned_date`，截止日期保持不变；完成与归档保留计划日期，重复任务生成的下一实例不带计划日期；新增 `list_planned_todos` 命令按需读取有计划的未归档条目（含已完成），本地只保存当天的重点与手动顺序（v3），旧版 v1/v2 本地选择在首次加载后一次性写回条目的计划日期（失败时保留旧数据以便重试）。
- (todos) 待办工作台与日历按计划日期展示：工作台「我的今天」保留已完成的计划条目并显示删除线与勾选标记（不再计入预估时长、不能设为重点或拖动排序，仍可移出），未完成的昨日计划进入「昨日待整理」；日历今天格子按手动顺序显示今天的计划条目（含子项与已完成），过去日期按计划日期显示只读的「当日计划」（淡紫色虚线，已完成条目显示删除线且不可拖动，已按截止/创建日期落在那天的条目仍可拖动），未来计划日期不显示；图例、悬浮提示与读屏标签同步更新。
- (release) 两阶段本地发布流程与 Release 正文校验：新增 `scripts/release.mjs`（Pass 1 同步 11 个版本/清单/文档文件并把 `CHANGELOG.md` 的 `## [Unreleased]` 改为目标版本，`RELEASE.md` 未整理时停下等待整理；Pass 2 只暂存 12 个发布文件、提交 `chore(release): bump version to X.Y.Z` 并创建 annotated tag `vX.Y.Z`，不 push、不本地打包）与 `scripts/validate-release-version.mjs`（CI resolve 阶段复核 tag 身份、发布提交主题/文件白名单/非合并提交、`Cargo.lock` 仅根包版本变化与 `RELEASE.md` 提交链接）；`RELEASE.md` 成为 GitHub Release 正文唯一来源，CI 先建 draft，全部校验、测试与构建成功后由独立 publish 任务公开；新增 Conventional Commits 本地 Git hooks 与 PR 检查、`.nvmrc`/`rust-toolchain.toml` 工具链固定、只读提交摘要 `scripts/changelog.mjs` 以及 `docs/RELEASE.md`、发布技能与模板。

## [3.8.0]

- (release) 修复 MSVC 19.44 的 `/O2` 自动向量化在默认 x64 目标下为内置 SQLite 生成 AVX-512VL（EVEX）指令（`vpmullq`）的问题：通过 `.cargo/config.toml` 为 C 编译启用 `/Os`，发布产物经 `dumpbin` 与守卫确认无 AVX-512；同时 AVX-512 守卫只把带地址前缀且后跟指令字节的 `62` 行视为 EVEX，避免把 dumpbin 折行立即数或 `.text` 内嵌数据误判为 EVEX。 — ([`597d9ae`](https://github.com/muutot/keymouse_monitor/commit/597d9ae))
- (docs) 文档与实现对账：README 更新日志级别/轮转枚举与相对 `logs` 目录解析、已忽略的 `update_mode`、`rawinput` 通过隐藏顶层窗口与 `RIDEV_INPUTSINK` 采集键鼠、E2E 下 `_summary` 峰值仍为明文与纯空白口令被拒绝、API Host/Origin/Sec-Fetch-Site 校验与可选 `api_token`、便携目录权限提示、覆盖导入按日期整日替换语义、`db/crash.log` 位置与 256 KiB 上限、`--notify-test` 失败退出码 3 与 `--dry-run`、待办/会议只读健康警告；DEVELOPMENT 同步 `TODO_SCHEMA_VERSION = 9` 与版本同步清单，新增 `scripts/docs-consistency.test.mjs` 校验文档枚举、schema 与安全说明。 — ([`375f32e`](https://github.com/muutot/keymouse_monitor/commit/375f32e))
- (runtime) 加固运行期安全与持久化：本地 API 校验 Host/Origin/Sec-Fetch-Site 并支持可选 `api_token`，导入限制 100 MB、日期范围校验且导出进度会话完成后过期回收；便携模式尽力将配置、数据库与日志目录收紧为仅当前用户与 SYSTEM 的受保护 DACL；覆盖导入按备份覆盖到的每个日期整日替换分钟活动与日统计，累计计算防溢出并在数据库降级/恢复后刷新报表缓存；焦点事件经有界队列串行处理并在退出时丢弃陈旧工作；本地加密升级为每库随机盐 v4 PBKDF2（60 万次）并迁移旧安全块、拒绝纯空白口令；待办改用紧凑 JSON 落盘，新增有界崩溃/错误日志、待办与会议健康状态、托盘模式待保存错误补发与 toast 注册失败记录；补齐导入/API/提醒假时钟测试，冒烟网络探测改用 366 天范围内的日期。 — ([`c7f54dd`](https://github.com/muutot/keymouse_monitor/commit/c7f54dd))
- (todos) 待办详情与清单稳定性：详情在选择刷新、筛选、已完成/归档视图切换后保持一致，上一条/下一条不再越界跳转，按需加载失败提供重试；写入失败保留输入与草稿，进展编辑按条目 ID 关联，日期/时长/清空时间校验与后端一致，会议关联先剔除失效待办再计入 50 条上限；弹窗补齐 Tab 焦点圈闭与 Escape 分层，下拉/日期弹层打开时不被详情快捷键抢占，日期时间分段可编辑、分类 chip 支持键盘操作；清单派生数据 memo 化、会议重载与待办写入解耦、新建弹窗取消后重置、下拉展开时忽略列表快捷键；跨午夜自动刷新「我的今天」、演示进度使用本地日期；待办页常驻显示待办/会议只读与隔离健康警告，托盘模式补发保存失败提示，导入覆盖说明同步日期级替换语义。 — ([`7a53a2b`](https://github.com/muutot/keymouse_monitor/commit/7a53a2b))
- (ui) 浏览器演示模式的应用分类新建/合并/取消归类改为只读，工作台到期卡片与面板只统计顶层条目并共用 `dueState`。 — ([`0817272`](https://github.com/muutot/keymouse_monitor/commit/0817272))
- (ui) 浏览器演示模式对齐 Rust 待办/会议契约（日期四位年夹取、修剪、级联删除、重复规则校验、本地时间戳、演示写入走校验），隐藏标签页保持加载状态并在退出演示后清除旧报表，键盘调节提前提醒同样持久化，前台锚点跟随今天、分类筛选跨时段重置，悬浮面板减少重复键盘映射 DOM 写入与无效前台请求，新增待办/会议/提醒 IPC wire 测试。 — ([`0aeefa7`](https://github.com/muutot/keymouse_monitor/commit/0aeefa7))
- (desktop) 启动失败统一上报错误，悬浮窗按物理像素在 HiDPI、负坐标与显示器切换下停靠并记忆；待办/会议命令移到阻塞线程池；`--notify-test` 失败退出码改为 3；磁盘缓存在读取前检查大小并清理失败临时文件；保存还原窗口矩形并原子写面板/提醒文件；托盘动作与提醒写入失败不再只打日志；应用图标查找增加有界负缓存；收紧 CSP 与能力描述；冒烟测试将 `tray_visible` 视为提示。 — ([`70d7e9c`](https://github.com/muutot/keymouse_monitor/commit/70d7e9c))
- (runtime) 导入先写阶段日志再落库并在完成后清除，不持数据写锁加载所需日基数并在此之前暂停发布实时绝对计数，归档缓存设上限并随界面释放清空，前台备份行先校验再提交，启动检查 UsageStore 可写并在状态中暴露前台错误，应用时长与分类同事务更新，兼容服务采用工作目录裸 `monitor.sqlite`，降级回退结果不跨健康变化缓存。 — ([`a4ffcd2`](https://github.com/muutot/keymouse_monitor/commit/a4ffcd2))
- (database) MongoDB 导出只给单侧日期时正确过滤，主库无 fallback 时保留待同步写入并用原子日志幂等重放，覆盖导入同步替换日摘要峰值，本地校验错误不再触发熔断，回退库镜像整日数据与归属，打开时创建摘要/应用索引，v3 安全块绑定 AAD 并补离线测试。 — ([`ad3a82f`](https://github.com/muutot/keymouse_monitor/commit/ad3a82f))
- (reminders) 提醒时间按本地墙钟处理夏令时（回拨取较早时刻、跳过取推后时刻），保留秒级提前量使提醒/到点文案区分，`next_wake` 基于本轮时钟避免跨秒漏提醒。 — ([`42efb0a`](https://github.com/muutot/keymouse_monitor/commit/42efb0a))
- (todos) 父项被清空或归档时子项提升到顶层，500 条顶层上限只统计活跃行并在报错中说明，已完成/已归档父项拒绝新子项，只读待办库在备份损坏文件后可从导入快照恢复，树遍历改用 `TodoIndex` 索引并补排序边界测试。 — ([`ebccf9a`](https://github.com/muutot/keymouse_monitor/commit/ebccf9a))
- (tools) 按键与扫描码映射在工具间共享并补齐缺失键，Raw Input 隐藏窗口校验窗口过程与类名并在失败时清理，释放 `WM_INPUT` 缓冲、隔离 mouse_bench 进程、`db_check` 只读打开 SQLite 并解析 Mongo URI，`changelog_fmt` 对齐宽度检查与 CRLF 保留。 — ([`1d1d58f`](https://github.com/muutot/keymouse_monitor/commit/1d1d58f))
- (ui) 会议可见范围覆盖整月网格并处理夏令时空档，折叠已编辑日程前提示，禁用控件提示改用 `elementFromPoint` 命中并缓存，下拉框支持键盘导航与 ARIA 状态。 — ([`d7aa8bc`](https://github.com/muutot/keymouse_monitor/commit/d7aa8bc))
- (ui) 日期时间草稿统一分段校验并拒绝非法输入，数值保存筛选条件归一化匹配，快速添加的优先级/时间解析要求词边界并强制日期时间配对，浏览器导入预览接受当前待办导出格式。 — ([`9082a30`](https://github.com/muutot/keymouse_monitor/commit/9082a30))
- (release) CI 拆分构建与发布任务并默认关闭检出凭据、增加 PR 检查与 Dependabot、`cargo --locked` 校验、`dumpbin` 输出缺失与 EVEX AVX-512 编码检测，版本守卫覆盖 Cargo.lock、package-lock、README、DEVELOPMENT 与 `static/icon/app.rc`，构建脚本报告图标与资源写入失败。 — ([`85bdac8`](https://github.com/muutot/keymouse_monitor/commit/85bdac8))
- (database) 旧版 `(date,key,count)` 平面表在事务中迁移并保留备份重命名，合并导入传播宽表读取错误而不是吞掉。 — ([`e55ec22`](https://github.com/muutot/keymouse_monitor/commit/e55ec22))
- (runtime) 降级导出与退出保存修复：MongoDB 主库不可用而回退到本地缓冲时拒绝输出不完整备份；`stop()` 首次落盘失败时保留保存循环与前台采样器继续运行；修正前台空闲归属的实际输入时刻、退出时收尾未保存计数与前台会话、相对日志路径解析到单一 `logs` 目录并暴露保存线程异常。 — ([`2661ada`](https://github.com/muutot/keymouse_monitor/commit/2661ada))
- (todos) 清单页移除行首拖动手柄，改为从条目行空白或标题区域直接拖动：智能排序下拖到同级条目的上/下边缘显示插入线并调整顶层或同父项下的子项顺序（隐藏的已完成/已归档子项一并计入完整顺序保存），拖到另一条待办中间仍设为子项、拖到顶部「拖到此处设为顶层」区域仍移回顶层，其他排序下不触发排序；新增 `reorder_todo_roots` IPC 与 `TodoStore::reorder_roots` 持久保存未完成顶层顺序（完成顶层后清除手动槽位，重新打开回到视图顺序），保留条目行双击展开并通过读屏状态区播报排序结果，浏览器演示模式与后端排序一致，拖动期间禁止选中文本。
- (network) 新增「网络流量」页面、总览卡片与悬浮总览实时网速：托盘后台每 5 秒低频采样网卡计数、窗口可见时每秒刷新上下行速率，按本地日期把每日上下行字节总量存入独立数据库 `network.sqlite`；支持自动选择、全部网卡或指定网卡（按 GUID 保存于 `network-settings.json`），提供区间趋势图、今日/本月/累计统计、数据表与 `/api/network`，新增 `get_network_report`、`set_network_selection`、`set_network_live` IPC 命令与 `network-live` 事件；仅统计网卡总字节数，不记录网址、域名、IP、MAC 或数据包内容，可在 `config.json` 的 `network.enabled` 关闭，备份导入导出包含可选 `network` 字段（旧备份导入后保留现有流量）。
- (todos) 父项选择器改用 ARIA 树语义（`role="tree"` / `treeitem`、层级与展开状态、完整祖先路径和不可选原因读屏标签），支持方向键在搜索结果与候选项间移动、左右键展开/折叠、Tab 焦点留在菜单内，空白搜索或输入法组合中的回车不再误选「无（顶层）」，不可选原因提示显示在菜单之上，触发按钮读屏名称包含当前父项。 — ([`7225ee6`](https://github.com/muutot/keymouse_monitor/commit/7225ee6))
- (todos) 父项候选与校验改用待办摘要的全量计数：已完成/已归档子项同样计入满员父项，顶层达到 500 条时详情选择器与拖动都不允许移回顶层，保存前同样拦截；手改文件中的循环父项链接与后端一致拒绝作为父项；候选树提前剪除超深分支并延迟拼接路径，深链候选项构建由二次方降为线性。 — ([`0eb44f7`](https://github.com/muutot/keymouse_monitor/commit/0eb44f7))
- (todos) 待办详情「子项」页签现在按需加载并列出已完成与已归档的直接子项（加载中显示提示，完成后直接列出全部直接子项并按全部直接子项统计进度），清单中仍只显示未完成子项；已完成或已归档的子项与父项不能再添加下级子项，已完成或已归档的子项也不再提示可拆分；拖动排序仅在摘要确认子项完整时可用（包含已完成的同级子项），加载中或摘要缺失时禁用；按需家族行绑定到拉取时的详情 id，已完成/已归档详情写入后自动重拉，完成根待办时详情保持挂载不丢失页签与草稿。 — ([`523250f`](https://github.com/muutot/keymouse_monitor/commit/523250f))
- (ui) 修复下拉选择框（含待办详情「父项」选择器）按下时整体缩小的问题：`.app-sort-trigger` 覆盖全局按钮按压缩放，触发框保持稳定不抖动。 — ([`55d2dba`](https://github.com/muutot/keymouse_monitor/commit/55d2dba))
- (todos) 详情页「父项」选择器改为按层级逐级展开的多级列表：默认只显示顶层候选，点击箭头逐层展开，打开时仅展开当前父项所在路径，搜索可直达任意层级并保留祖先路径；满员父项作为不可选分组仍可展开选择其子项，重复任务或失效选择仍保留「当前选择：…」回退行。 — ([`89967ce`](https://github.com/muutot/keymouse_monitor/commit/89967ce))
- (ui) 偏好设置 → 外观新增「默认统计时段」：可选今天 / 本周 / 本月 / 近 7 天 / 近 30 天，切换后立即应用到当前工作台并记住选择（仅写入本机 localStorage，写入失败不影响本次切换）；打开工作台时按已保存的快捷预设初始化统计区间，未设置时默认近 7 天，悬浮总览仍默认显示今天，自定义区间不会保存为默认；悬浮总览加载占位时段跟随当前选中的快捷预设。 — ([`95b4739`](https://github.com/muutot/keymouse_monitor/commit/95b4739))
- (ui) 侧边栏移除顶部「个人工作台」卡片（含「工作空间」小标题）与底部「只记录频次」隐私说明卡，保留品牌标识、主导航、偏好设置入口与版本号；同步移除不再使用的 `.workspace`、`.nav-caption`、`.privacy-mini` 样式及其主题与窄屏覆盖。 — ([`2280b49`](https://github.com/muutot/keymouse_monitor/commit/2280b49))
- (categories) 应用归类「待归类」页签的每个应用行在「归类到…」下拉旁新增独立「添加到其它」按钮，一键把应用归入内置「其它」（No Kind）分类并移出待归类，无需打开下拉菜单；「归类到…」下拉不再重复列出内置「其它」，No Kind 页签每行新增取消归类按钮（移回待归类），双栏在 1080px 以下提前改为单栏以免行内按钮挤压应用名；沿用 `assign_app_category` / `unassign_app` IPC，schema 不变。 — ([`c104c9a`](https://github.com/muutot/keymouse_monitor/commit/c104c9a))

## [3.7.0]

- (todos) 支持修改待办父项与拖动调整层级：详情页新增可搜索的「父项」选择器（选「无（顶层）」移回顶层，已完成/已归档条目只读，切换重复规则时保留已选父项），清单页每条未完成条目行首新增拖动手柄，拖到另一条待办上设为它的子项，拖到顶部「拖到此处设为顶层」区域移回顶层；移动时整棵子树随行并按新父项顶部插入，沿用 5 层上限、每父项 100 个子项、禁止循环/自指、重复任务需先取消重复等校验，桌面端、浏览器演示模式与 Rust 存储一致，IPC 仍复用 `update_todo` 的 `parent_id` 稀疏补丁（schema 不变）。 — ([`c2becc5`](https://github.com/muutot/keymouse_monitor/commit/c2becc5), [`fb0a6ca`](https://github.com/muutot/keymouse_monitor/commit/fb0a6ca))
- (todos) 工作台「我的今天」的手动排序由上移/下移按钮改为行首拖动手柄：按住拖动时预览并高亮目标行，松开后按目标位置提交顺序，也可聚焦手柄后按 ↑ / ↓ 调整；单条或保存中禁用手柄，窄屏下操作按钮换行而手柄与标题保持同行，顺序仍只保存在 localStorage，不改动截止日期、todos.json 或 IPC。 — ([`21060da`](https://github.com/muutot/keymouse_monitor/commit/21060da), [`cf061cb`](https://github.com/muutot/keymouse_monitor/commit/cf061cb))
- (todos) 待办详情「子项」页签的新增子项输入框移到子项列表上方，新添加的子项排在同级最前（已有子项顺序顺延不变，手动拖动排序照常保存），桌面端与浏览器演示模式一致。 — ([`55202be`](https://github.com/muutot/keymouse_monitor/commit/55202be))
- (todos) 已完成不再自动归档，而是保留在清单的「已完成」智能视图中（仅在打开时按需读取），点击「已完成」旁的「归档」按钮后才移入「归档」页签；归档页签支持搜索、打开详情、移回已完成、标记为未完成（恢复）、删除与「清空归档」，「清空已完成」只删除未归档的已完成条目，两者都先确认条数并保存本机快照；新增 `list_completed_todos`、`archive_completed_todos`、`set_todo_archived`、`clear_archived_todos`、`clear_archived_todos_with_snapshot` IPC 命令，`todos.json` 升到 schema v9 新增 `archived` 字段（旧文件中的已完成条目读取为未归档），常规视图仍不加载已完成与归档条目，导出/备份包含全部条目。 — ([`5741653`](https://github.com/muutot/keymouse_monitor/commit/5741653))
- (ui) 分析、会话、设置与待办各面板的常显说明（每日趋势与时段对比、统计方法与覆盖、完整键鼠热力分布、应用输入排行、前台时长、会话时长分布、会话开始时段、活动时间线、待办提醒、数据备份、隐私边界、归档、待办日历、会议日历、全部待办与四象限）统一收进标题旁的信息按钮，悬停标题、聚焦或点击按钮时以自绘悬浮卡片弹出；随状态出现的提示（浏览器预览、日期回拨）与破坏性操作弹窗里的确认警告仍直接显示。 — ([`bf35751`](https://github.com/muutot/keymouse_monitor/commit/bf35751))
- (todos) 工作台「我的今天」「今天与逾期」的常显说明收进标题旁的信息按钮，悬停标题、聚焦或点击按钮时以自绘悬浮卡片弹出；指标说明、面板标题说明、待办各视图的原生 `title` 气泡全部改用同一套 `data-tip` 悬浮卡片（含柱图与趋势图提示，长说明自动换行并按视口夹取位置），并支持键盘聚焦触发、Esc 关闭与读屏描述；柱图合计行改用 `--muted` 以满足对比度要求。 — ([`e8511c4`](https://github.com/muutot/keymouse_monitor/commit/e8511c4), [`70c7dd7`](https://github.com/muutot/keymouse_monitor/commit/70c7dd7))
- (todos) 已归档的待办不再出现在清单、日历、四象限等常规视图，也不随常规列表加载，而是集中到新的「归档」页签，仅在打开归档页签或归档已完成条目时按需读取：可按标题/备注/标签搜索、打开详情、移回已完成、标记为未完成（恢复）、删除，或在此执行「清空归档」（先确认条数并保存本机快照）；常规视图的「今天完成」、子项进度、归档计数与清空确认条数改由后端摘要提供，会议中已关联的归档待办与详情跳转按需读取对应子树，导出/备份仍包含全部条目；新增 `list_archived_todos`、`get_todo_summary`、`get_todo_subtrees` IPC 命令。 — ([`a7a9734`](https://github.com/muutot/keymouse_monitor/commit/a7a9734), [`260b2ea`](https://github.com/muutot/keymouse_monitor/commit/260b2ea))
- (todos) 清单智能视图「今天」现在同时列出截止日期是今天的条目与已加入「我的今天」的条目（含任意层级子项与无截止日期条目），加入/移出「我的今天」后列表即时更新。 — ([`605ac7b`](https://github.com/muutot/keymouse_monitor/commit/605ac7b))
- (todos) 待办日历「我的今天」条目不再叠加淡紫内描边，改用淡紫色左边框与向右渐淡的浅紫渐变，图例改为淡紫竖条；周/月条目新增 ×、日视图卡片旁新增「移出今天」按钮，可直接取消当天选择（含子项、不改截止日期），并弹出「已移出我的今天」提示；最窄月视图格子内按钮收窄为右侧竖条但保持可见可点。 — ([`8cc7cfa`](https://github.com/muutot/keymouse_monitor/commit/8cc7cfa), [`f589735`](https://github.com/muutot/keymouse_monitor/commit/f589735))
- (todos) 清单行「加入今天」按钮在条目已加入时以淡紫背景与描边高亮并切换为已加入图标，悬停保持高亮，同时通过应用提示条提示可在「日历」查看或已移出；加入/移出仍只写 localStorage，不改截止日期。 — ([`f5c78e6`](https://github.com/muutot/keymouse_monitor/commit/f5c78e6))
- (todos) 待办详情「子项」页签只列出当前条目的直接子项，不再在页签内展开更深层级；页签计数与「完成」进度同步只统计直接子项，直接子项行仍显示其下一层子项数量、可点击进入该子项详情，并可继续在其下添加、排序与删除子项。 — ([`df29e0d`](https://github.com/muutot/keymouse_monitor/commit/df29e0d))
- (todos) 工作台移除底部的「开始五步周回顾」按钮，周回顾入口保留在清单页签工具栏（快捷键 R 不变），并移除不再使用的 `.todo-workbench-review` 样式。 — ([`9dcc08d`](https://github.com/muutot/keymouse_monitor/commit/9dcc08d))
- (meetings) 周期会议编辑弹窗把当前编辑的日程与时间收进标题栏类型标签旁的紧凑标签，不再在页签下方单独占一行；修改范围说明收在标签内的信息按钮中按需展开，展开后的说明以及孤立记录、改为一次性会议等提醒显示在标题栏下方，说明按钮支持键盘展开/收起。 — ([`59f58d1`](https://github.com/muutot/keymouse_monitor/commit/59f58d1), [`9b22c48`](https://github.com/muutot/keymouse_monitor/commit/9b22c48))
- (todos) 清单页签移除内联快速添加框，在智能视图与排序同一行右侧新增「新增」按钮（默认可用，快捷键 A）；点击打开根层「新建待办」弹窗，保留快速添加自然语言解析、识别字段逐项取消、「保存并加入我的今天」、错误提示与取消/添加操作，保存成功后清空输入并关闭弹窗，保存中不可关闭；弹窗错误使用独立状态与主题色，窄屏旧规则仅作用于详情面板；schema 与 IPC 不变。 — ([`fda6b08`](https://github.com/muutot/keymouse_monitor/commit/fda6b08))
- (todos) 「我的今天」选中的条目（含任意层级子项）现在按手动顺序显示在待办日历的今天格子与日视图中，排在该日普通条目之前并列入「我的今天」图例，今日重点以金色 ★ /「重点」徽标标记；顶层条目从今天的格子拖到其他日期会在改期成功后同时移出「我的今天」，子项保持不可拖动、请在详情中改期；月视图按完整月历网格（含前后补位日）覆盖今天。工作台「我的今天」每行改为单行显示标题、截止日期与操作按钮（标题过长省略，重点条目带金色星标），窄宽度下自动改为单列或换行。 — ([`1bd167f`](https://github.com/muutot/keymouse_monitor/commit/1bd167f))

## [3.6.1]

- (todos) 父项详情新增「手动完成」开关：开启后子项全部完成不会自动完成父项，需手动勾选父项才完成（重开任一子项仍会重开父项，显式完成父项仍级联完成子项），重复任务在父项手动完成后才生成下一实例并沿用该开关；`todos.json` schema 升至 v8，旧文件缺省为关闭、下一次写入升级，前端类型、导入预览、浏览器演示导出与文档同步。 — ([`e06206a`](https://github.com/muutot/keymouse_monitor/commit/e06206a))
- (meetings) 周期会议新增「会议总结」页签（多行文本域，最多 10000 字符），并将地点、备注、会议总结与关联待办改为按每次日程（`YYYY-MM-DD`）分别保存在会议记录的 `occurrences` 中，各次日程互不共享；主题、开始时间、时长与周期规则仍作用于整个系列。编辑弹窗顶部显示当前编辑的日程，并在周期变化时提示将成为孤立记录的日期与改为一次性会议时会被删除的其他日程；点击日历条目与待办详情里的关联会议都会定位到对应日期并打开该次日程，待办详情按日程列出关联并标记「不在当前周期」的记录。`meetings.json` schema 升至 v3：读取 v1/v2 时把旧系列级内容挂到下一次（含今天）或已结束系列的最后一次日程，原文件不改动、下次写入自动升级；演示模式与测试同步 v3 行为。 — ([`79edb7d`](https://github.com/muutot/keymouse_monitor/commit/79edb7d))
- (todos) 四象限改为显示最深层未完成子项：行标题为从顶层到该子项的“父项-子项”路径（如 `a-b-d`、`a-c`），已完成子项省略，子项全部完成时只显示父项（父项也已完成则整条隐藏）；顶层条目仍按自身截止日期与优先级落位并显示其截止与标签，点击行打开最深子项；schema 与 IPC 不变。 — ([`5b2ad42`](https://github.com/muutot/keymouse_monitor/commit/5b2ad42))
- (ui) 修复待办日历垂直居中：月历条目的圆点与首行文字中心对齐，不再贴住上边框；日视图仅含一行标题的卡片正文在左侧两行时间列的高度内垂直居中。 — ([`e50e018`](https://github.com/muutot/keymouse_monitor/commit/e50e018), [`2c15023`](https://github.com/muutot/keymouse_monitor/commit/2c15023))
- (todos) 清单中任意层级的未完成子项现在与顶层条目一样可「加入今天」，加入/移出只写 localStorage，不改截止日期、todos.json、schema 或 IPC；已完成、空白条目不参与。 — ([`287fa00`](https://github.com/muutot/keymouse_monitor/commit/287fa00))

## [3.6.0]

- (performance) 报表按持久化版本缓存历史聚合与归档日摘要，连续输入刷新只叠加内存实时增量，不再重复扫描整段数据库或解压历史归档；归档日摘要跨保存复用，前端实时计数仍随输入更新。 — ([`ba96a4c`](https://github.com/muutot/keymouse_monitor/commit/ba96a4c))
- (release) 加固发布守卫：AVX-512 扫描覆盖 zmm0–31、高半区 ymm/xmm 与 k0–7，构建配置固定 `target-cpu=x86-64` 基线；发布前要求主程序与至少一个 NSIS 安装包都存在且非空，校验和覆盖全部上传产物，缺失文件直接失败。 — ([`c73ba0b`](https://github.com/muutot/keymouse_monitor/commit/c73ba0b))
- (todos) 重复父项经最后子项自动完成时同样生成下一实例并保留月度锚点；子项重复规则和缺少截止日期的重复规则在前后端统一拒绝并提示。 — ([`a2a7659`](https://github.com/muutot/keymouse_monitor/commit/a2a7659))
- (todos) 待办日期弹层翻月只切换视图，不再改写已提交日期或给空日期填入 1 日，只有点击日期才写入表单。 — ([`b9d9db2`](https://github.com/muutot/keymouse_monitor/commit/b9d9db2))
- (todos) 快速添加按实际匹配的时间文本长度切分，支持“9:30复盘”等无空格中文与 12 小时制后缀，校验时间合法且有限，无效时间保留在标题中。 — ([`4b61f58`](https://github.com/muutot/keymouse_monitor/commit/4b61f58))
- (todos) 提前提醒量区分“跟随全局”（空）与“0 秒到点提醒”，编辑后保存不再把 0 秒重置成默认值。 — ([`79f75f3`](https://github.com/muutot/keymouse_monitor/commit/79f75f3))
- (foreground) 前台时长随普通统计节流自动刷新，并在隐藏/恢复、失败或并发刷新时补齐尾部重试，不再需要手动刷新。 — ([`342d83a`](https://github.com/muutot/keymouse_monitor/commit/342d83a))
- (data) 存储与导入可靠性修复：启动/读取失败不再按空日覆盖已持久化统计并标记降级（`032c9a9`、`9cd551e`），时钟或时区回退时恢复目标日基数（`ef0f41d`），导入按阶段日志幂等并在部分失败后重载权威快照、统一合并/覆盖语义（`fe89e0c`、`138ba22`、`fc686a5`），前台导入原子替换并封闭采样会话（`8b3ca10`、`07df71f`），同步日志持久化且重连只重放脏日期（`4dc545d`、`da6bb53`），E2E 多设备计数去重（`448f3a4`），旧版长格式 SQLite 自动迁移（`6845689`）。
- (database) MongoDB 明文导入先完整校验再写入并按日 upsert（`01be065`），增加懒连接、超时熔断与批量同步，避免启动、保存和报表关键路径被长时间阻塞（`fff42d9`）。
- (ui) 修复待办与周回顾弹窗挂到页面根层且统一保存/取消状态（`d6b8022`）、Escape 按输入/内联编辑/弹层上下文分层关闭（`cb6eab9`）、浅色主题高对比强调色文字（`7c7e3bc`）与月历条目按单元格宽度分档显示（`f0b310b`）；并修复“我的今天”首屏误清已选任务（`2423aa5`）和保存筛选空 ID 互相覆盖（`aac49ef`）。
- (testing) 孤立验证与便携模式强制使用临时配置/数据库/WebView profile 并清理环境变量覆盖，不读取用户数据（`d8a1442`）。

- (meetings) 待办详情「关联会议」与会议编辑「关联待办」列表支持点击跳转：点击关联会议会关闭待办详情、切到「会议」页签并打开对应会议的编辑弹窗；点击会议编辑里的关联待办会关闭会议弹窗并打开对应待办详情。关联条目改为可键盘聚焦的按钮（带箭头与悬停提示），「取消关联」仍是独立按钮；跳转会关闭当前弹窗，未保存的修改不会保留。schema 与 IPC 不变。
- (ui) 修复保存筛选与周回顾弹窗位置偏到面板底部、遮罩只盖住面板的问题：两者改为通过 body 门户渲染进全视口固定遮罩（深/浅主题遮罩一致，保留下拉菜单在遮罩之上），Esc 优先收起已展开的下拉菜单再关闭弹窗，打开时聚焦筛选名称并恢复原焦点；同时重排保存筛选弹窗（名称标签上移、条件组合分段选择显示选中态、条件下拉与输入框等宽对齐、无值条件不留空列、窄屏两行布局、操作栏左置删除筛选），并补齐静态回归测试。
- (ui) 修复前台时长页总览小卡（前台总时长 / 占用应用 / 覆盖天数）在浅色模式下几乎看不见轮廓：`.fg-overview-card` 改用与 `.panel` 一致的亮描边与玻璃填充（浅色白描边 + .38 白底并保留固定底色，深色亮边），不再使用随主题翻转变暗的 `rgb(var(--glass-rgb) / .16)` 低透明度描边与 `--glass-fill-soft` 底色。
- (ui) 待办日历日视图的待办卡片不再单独一行重复显示截止标签（左栏已显示时间与状态：已完成/今天/逾期/无截止），标题、标签与备注更紧凑；完整截止信息仍保留在悬停提示中。
- (ui) 修复浅色模式下待办详情「删除」按钮文字发淡：`.danger-button` 新增浅色主题配色（深红文字 `#9f1239` + 浅红底色，对比度约 4.8–6.1:1），深色主题保持原样。
- (ui) 待办主标签页（工作台/日历/四象限/清单/会议）图标与文字垂直对齐：收紧按钮行高到 1，避免文字被 1.6 倍行盒抬高约 1px、图标显得偏低。
- (meetings) 会议编辑弹窗拆分为「基本信息 / 关联待办 / 周期与预览」多个页签；关联待办与待办详情的「关联会议」页签都只显示已关联项，通过「添加关联」弹窗搜索并勾选可关联项后保存（会议编辑里加入草稿，保存会议生效）；两处复选列表改为对齐的卡片式行布局。待办与会议支持双向关联：会议最多关联 50 条待办（可一键清理已删除待办留下的失效关联），待办详情可查看并取消关联会议；关联 ID 存于会议记录的 `todo_ids`，`meetings.json` schema 升至 v2（读取 v1 时 `todo_ids` 默认为空、下次写入自动升级），`todos.json` schema v6 与现有待办行为不变。
- (demo) 浏览器演示模式（`?demo=1`）同时启用待办与会议演示数据：待办覆盖截止日期与时间、优先级 0–3、标签、备注、预估时长、提前提醒、每天/每周/每月重复、进展记录、五层子项、已完成/逾期/今日到期与四象限/周回顾各视图，并预置「我的今天」（含今日重点与昨日待整理）和保存筛选；会议覆盖一次性与每天/每周/每月重复、重复间隔、每周多天与结束日期（含已结束周期）；演示模式下可新增、编辑、删除待办与会议、管理进展、清空已完成，全部只在内存中生效、不落盘，刷新后恢复初始示例，退出演示同步清空；`?todos-demo=1` 旧入口保留。
- (ui) 修复浅色模式下选中态文字发白：页签、主按钮等选中项此前被后段深色色板覆盖成浅天蓝（对比度约 1.3:1），现恢复浅色主题的深蓝选中文字（对比度 ≥ 4.5:1）。
- (ui) 应用分类面板的合并目标下拉支持搜索（同时匹配显示名和 exe 名，回车选中首项），应用列表、合并栏与下拉选项统一按 `appName` 显示名称，不再露出 `.exe` 后缀。
- (ui) 待办与会议日历的状态/类型图例和「本视图 N」计数并入顶部「日/周/月 + 日期范围」工具行，不再单独占一行；待办日历与会议日历的周/月视图在窗口较高时自动拉伸填满剩余高度。
- (ui) 待办日历周视图的日期格加高（最小高度由 138px 提升到 180px），每日待办较多时不易拥挤。
- (ui) 待办日历接入会议日历的日/周/月视图外观（保留拖动改期与状态/优先级标记），并移除无用的「日程」尺度；待办与会议周视图均改为四列分组：周一单独一列，周二/周三、周四/周五、周六/周日各占一列。
- (todos) 子项支持多层嵌套（含顶层最多 5 层）：完成/重开沿整棵子树双向级联，删除/清空已完成移除整棵子树，清单与详情按层渲染并保留各层展开状态与同级拖动排序，可对任意子项继续添加下级子项，Markdown 与每周清单导出按层级缩进；schema 仍为 v6、IPC 不变，旧单层文件直接兼容。
- (meetings) 待办页新增「会议」页签：日/周/月日历展示周期与一次性会议，右上角「增加会议」与点击日历中的任意会议都会打开编辑弹窗，可设置每天/每周/每月重复间隔、每周重复日期与结束日期；周期会议用蓝色、一次性会议用金色区分并附文字图例与标记，编辑或删除作用于整个系列；会议单独保存在本机 `meetings.json`（schema v2），`todos.json` schema 与现有待办行为不变。
- (ui) 数据备份页的「完整数据备份」更名为「键鼠统计备份」，说明 JSON 备份包含日统计、应用统计、分钟活动明细与前台时长，不包含待办清单、应用分类与偏好设置；导出弹窗、导入提示与保存对话框筛选名同步调整。
- (todos) 五步周回顾可为每步选择具体待办，记录决定时保存所选 ID 并在本轮决定中显示；选择只存在当前会话，不修改待办内容、schema 或 IPC。
- (todos) 「我的今天」显示所选任务的预估分钟数；未估时或不合理时长按 0 计，不设置任意时间预算或过载阈值。schema 与 IPC 不变。
- (todos) 工作台「今天与逾期」行可直接加入/移出「我的今天」或标记完成；未来截止行保持只读。选择只写 localStorage，完成仍走现有后端路径，不改截止日期、schema 或 IPC。
- (todos) 每月重复待办持久化锚点日：31 日系列经 2 月落到 28/29 日后，后续周期仍回到 31 日而不是永久停在短月日期；`todos.json` schema 升至 v7（旧文件按当前截止日补齐锚点，下次写入升级），IPC 不变。
- (todos) 读取到较新 schema 或无法安全读取的 todos.json 时暂停写入，避免下一次编辑把原文件覆盖成空清单；用户显式导入有效备份后恢复写入。schema 与 IPC 不变。
- (todos) 工作台新增本地「我的今天」：可主动选择当天任务、标记最多三项重点；跨天未完成选择进入「昨日待整理」手动决定，加入/移出都不改截止日期。浏览器演示只在内存中保存，schema 与 IPC 不变。
- (todos) 快速添加预览支持逐项取消识别：取消的日期、时间、优先级、标签或重复片段原样回到标题，不再写入对应字段；取消状态仅在本次输入中有效，schema 与 IPC 不变。
- (todos) “重要”统一为高优先级（priority >= 3）：清单智能视图、下周重点与四象限共用同一判定；中优先级不再算重要。
- (todos) “清空已完成”先确认删除条数（含已完成父项与子项）；桌面端确认后先保存本地快照再清空，可用“恢复清单快照”撤销，浏览器演示不写入本地数据。
- (todos) JSON 导入改为先预览版本与顶层/子项/总条数，确认后才替换清单；桌面端自动保留导入前快照，可手动恢复，浏览器演示只预览计数。
- (todos) 日历新增只读“日程”尺度：按本地截止时刻的小时排列，未设时间单独显示，不把日期项伪装成零点。
- (todos) 重复任务重复点击完成只生成一次后续实例；再次完成仍会把后来新增的子项带入完成态，但不刷新完成时间。
- (performance) 报表逐条合并与汇总分钟活动，修复历史应用名丢失；完整备份逐条序列化活动明细，加入归档读写基础。 — ([`56dd8ca`](https://github.com/muutot/keymouse_monitor/commit/56dd8ca757ebf01b88f75780d0ede21250770b56))
- (storage) 日志默认限制为 30 天、单文件 10 MiB、总容量 50 MiB，重复 ERROR 合并为计数摘要，退出时刷新。 — ([`ef7d136`](https://github.com/muutot/keymouse_monitor/commit/ef7d136c2b6be944307b9d9842ff34f130a6adac))
- (performance) SQLite 同次日快照合并事务并跳过未变化记录，保留绝对值覆盖和失败重试语义。 — ([`b060b3e`](https://github.com/muutot/keymouse_monitor/commit/b060b3e33a213c6b4a058194af83dabf082624d6))
- (memory) 前端及 Rust 图标缓存各限制为 256 项 / 2 MiB，全部窗口关闭后释放内存层，拒绝过期请求回填。 — ([`d38d2e0`](https://github.com/muutot/keymouse_monitor/commit/d38d2e0ee34c4b4408e370395d594dfc63c1f13b))
- (memory) 提醒关闭时不读取或克隆待办列表，也不因列表变化唤醒；重新启用时读取最新内容。 — ([`662c60f`](https://github.com/muutot/keymouse_monitor/commit/662c60fb3bd3e0bd41a19d210fb23cf299723845))
- (storage) 新增默认关闭的无损历史活动压缩归档，默认保留 180 天原始明细，保留查询与备份恢复能力。 — ([`8638361`](https://github.com/muutot/keymouse_monitor/commit/8638361397cb2d63383c757f8c2bec02872337ed))
- (todos) 清单新增框支持本地自然语言快速添加：识别“明天/下周一/12-20”等日期、中文与 24 小时时间、优先级、标签和重复规则，保存前显示字段预览；解析只处理用户输入的待办标题，不联网。
- (todos) 清单支持保存本地筛选条件（标题/备注/标签/优先级/日期/状态），按全部或任一条件组合，并只在 localStorage 保存视图设置，不改待办数据或 schema。
- (ui) 清单页键盘快捷键：A 聚焦新增、/ 聚焦搜索、J/K 切换任务、0 清除筛选；输入控件和弹窗打开时不劫持按键。
- (todos) 工作台新增手动五步周回顾（收集箱、逾期、停滞、估时负荷、下周重点），按本地日期统计并在本轮记录决定；键鼠统计不参与任务耗时判断。
- (ui) 鼠标热区紧凑标签改为「左前 / 左后」，与完整名称及右侧侧键命名一致。
- (ui) 修复输入趋势图例与折线颜色不一致：图例色块现在直接复用对应折线的主题色变量，不再被旧的点色样式覆盖。
- (todos) 修复 Markdown 导出测试在 UTC 的 CI 运行器上因硬编码 UTC+8 时间而失败的问题，发布构建不再被时区差异阻塞。

## [3.5.3]

- (todos) 清单视图现在支持双击父条目行展开/折叠子项；按钮、编辑框上的双击仍归控件本身，前 N 项与折叠显示共用同一个状态。
- (data) 启动全量同步现在复制完整的按日快照（计数/峰值/应用）、`tick` 模式在重连时不再丢失脏日期、SQLite 清空与导入边界改为原子/拒绝非法计数、MongoDB 配置加密失败时拒绝明文降级、应用合并保留来源分类、前台时长会话按本地小时切分并处理时钟回拨；本轮补齐空日期的按日替换、Mongo 导入范围校验、前台分段单事务写入与 DST 边界处理。
- (ui) 显式刷新立即更新前台数据、实时计数 DOM 索引只在根节点变化时重建、读屏标签随实时计数更新、退出浏览器演示后待办不再停留在示例数据；本轮修复已有应用分类不可见、普通统计刷新绕过前台节流、格式化函数变化后实时数字不更新。
- (release) CI 发布前校验所有版本文件与 CHANGELOG 一致，缺失发布说明直接失败；发布说明与版本守卫现在共用同一解析器，并修正 Cargo 版本读取与末节解析。
- (icons) Retry foreground process-name resolution with limited information and a window-class fallback so more future app records resolve to executable names and can show app icons — [`d507ddf`](https://github.com/muutot/keymouse_monitor/commit/d507ddf)

## [3.5.2]

- (todos) Child row reordering now uses pointer capture so the drag handle works inside the desktop WebView, and the redundant up/down/complete-all controls were removed — [`e3bf02f`](https://github.com/muutot/keymouse_monitor/commit/e3bf02f)
- (settings) The backup tab now pairs JSON/CSV and to-do export/import in separate cards — [`d11fb23`](https://github.com/muutot/keymouse_monitor/commit/d11fb23)

## [3.5.1]

- (todos) The list view can collapse sub-items, show only the first N, hide them, or
  show everything; the default is collapsed and the preference is stored locally without
  changing saved to-dos — ([`01ca6d2`](https://github.com/muutot/keymouse_monitor/commit/01ca6d2), [`95d22d0`](https://github.com/muutot/keymouse_monitor/commit/95d22d0))
- (todos) Child drag reordering is committed only on a successful drop, keeps a live
  preview order during fast drags, and refreshes after a partial bulk-complete failure;
  first-N previews now follow the saved child order used by the detail panel — [`3eda9e0`](https://github.com/muutot/keymouse_monitor/commit/3eda9e0)
- (desktop) The floating panel now remembers its position by default, and the sidebar
  tagline is shortened — ([`7669c3d`](https://github.com/muutot/keymouse_monitor/commit/7669c3d), [`dddde72`](https://github.com/muutot/keymouse_monitor/commit/dddde72))
- (ui) Neutralized the todo detail panel background — [`0d8a34c`](https://github.com/muutot/keymouse_monitor/commit/0d8a34c)

## [3.5.0]

- (todos) Sub-items can be edited in place and reordered with explicit up/down controls;
  their chosen order persists in `todos.json` v6, and files from older builds keep their
  existing sibling order on load. Weekly done/active text lists select whole
  parent/child groups and indent only the matching week's progress notes — ([`720535f`](https://github.com/muutot/keymouse_monitor/commit/720535f), [`52e80ef`](https://github.com/muutot/keymouse_monitor/commit/52e80ef), [`239c644`](https://github.com/muutot/keymouse_monitor/commit/239c644), [`b8a74e9`](https://github.com/muutot/keymouse_monitor/commit/b8a74e9), [`4144aaa`](https://github.com/muutot/keymouse_monitor/commit/4144aaa))
- (categories) Renamed apps can be merged into an existing identity from settings:
  historical foreground time, case variants and the category index all move to the
  target in one transaction — ([`720535f`](https://github.com/muutot/keymouse_monitor/commit/720535f), [`a0a754f`](https://github.com/muutot/keymouse_monitor/commit/a0a754f), [`4806de7`](https://github.com/muutot/keymouse_monitor/commit/4806de7))
- (desktop) The app is now branded FlowDesk in the UI, tray and installer, with code
  identifiers renamed accordingly; legacy config names, backup schemas, registry values
  and environment variables remain readable — [`a8d404e`](https://github.com/muutot/keymouse_monitor/commit/a8d404e)
- (desktop) Replaced the branded background icon with a transparent purple-to-teal line-art monitor, keyboard and mouse mark, regenerating the ICO and tray PNGs — [`41e6acd`](https://github.com/muutot/keymouse_monitor/commit/41e6acd)

## [3.4.0]

- Added a local to-do area beside the statistics, stored in `todos.json` and split into four views: a workbench (today's input next to what is due or overdue), a day/week/month calendar, four-quadrant prioritization, and a flat list with search and smart filters. Items carry priority, tags, notes, an optional due date plus time, an append-only progress log, and one level of sub-tasks with completion cascading both ways. Export/import lives in settings; browser previews get deterministic fixtures without touching desktop data.
- Added deadline-driven desktop reminders: the scheduler sleeps until the soonest upcoming deadline (or until the list changes) instead of polling, fires a configurable early reminder plus the deadline itself, and reports anything already overdue at startup. Toast delivery registers the AppUserModelId under HKCU so portable builds do not silently drop notifications.
- Rebuilt the priority picker with native radio semantics so a hover can never light up another option. Hardened typed date/time input: four-digit years, real calendar days including leap years, and 24-hour `HH:MM:SS` values are validated before reaching the model.
- Fixed the date/time popup never unmounting after dismissal — the render branch returned a popup even when closed, so state changes had no visible effect. Backdrop clicks, trigger toggling and date selection now dismiss reliably.
- Removed decorative glass gloss across the app: radial accent gradients, diagonal white sheens, inset highlight lines and ambient light spots are gone from panels, navigation, top bar, dialogs and charts. Selected states now share one restrained blue treatment instead of a bright gradient; the primary action buttons use the same palette.

## [3.3.1]

- Fixed the custom statistics date picker: its calendar now renders inside the modal dialog's top layer, anchors to the trigger with measured popup height, flips upward when needed, and uses a centered date cell with a themed outline for the selected day.

## [3.3.0]

- **E2E encryption actually works now**: `derive_key` opened the PBKDF2 algorithm provider, but `BCryptDeriveKeyPBKDF2` requires an HMAC-mode hash provider as its PRF -- the PBKDF2 provider opens fine yet the derive call rejects it with STATUS_INVALID_HANDLE, so every machine silently fell back to plaintext backups. Derivation now opens SHA256 with the HMAC flag; users who set a sync passphrase get real AES-256-GCM backups.
- Fixed the dashboard loading state getting stuck: a superseded report fetch left the `running` guard latched, so no request was in flight and the refresh icon spun until the next revision event; all dashboard data fetching now lives in one hook with shared fetch guards.
- Fixed foreground usage accounting: the daily/hourly dual-write could commit the daily row while the hourly write failed (now one transaction), and after a sleep/wake the reopen passed `None` so a focus switch to a different app silently dropped up to 5 seconds of usage (now immediate).
- MongoDB backend: by-day queries no longer degrade to one round trip per date (Hindsight reports now fold the range in a single cursor); secure export merges every device's snapshot per date before emitting instead of producing duplicate JSON keys for a day seen by multiple devices; bulk writes were rejected outright by MongoDB servers older than 8.0 (delete + insert instead).
- Fixed a non-latin category name collapsing to the id "cat" so the second Chinese-named category failed the unique constraint (stable hash fallback now); `assign_app` stores process names lowercased so `Code.exe` and `code.exe` no longer become two rows with one index entry; `url_encode` now escapes the full URI-unsafe set plus non-ASCII so credentials with %, + or CJK characters produce a valid connection string.
- Crypto: a v1 envelope whose random salt happens to start with the v2 marker byte (1 in 256) now falls back to the legacy decoder instead of erroring with the correct passphrase.
- Performance: the main SQLite backend gained a 5s busy timeout (category assignments no longer hit immediate SQLITE_BUSY during a rollover flush); secure export streams the cursor into the per-date merge instead of materializing the collection twice; the v2 migration no longer scans the whole secure collection on every steady-state boot (completion marker); the key-count DOM index is rebuilt only when its roots change.
- Refactor: extracted `SecureOps` so all encrypted MongoDB operations live in one struct instead of being interleaved with the plaintext path in every trait method; `DatabaseBackend` defaults that silently returned empty data now panic so a missing implementation can never hide behind a blank report; dead CSS layers removed.

## [3.2.0]

- Themed the keyboard/mouse heat colors and fixed white borders in dark mode: heat rules now carry the dark-theme selector so they actually override the older charcoal-glass rules instead of being silently outranked by higher-specificity selectors.
- Portal the custom-range calendar into the modal dialog's top layer so it paints above the backdrop instead of being dimmed behind it; removed the redundant checkmark from the apply button.
- Rebuilt the foreground page around a Hindsight-style layout with themed category colors, donut legend alignment, overview/ranking spacing, and a visible year-heatmap month separator in dark mode.
- Fixed backup-restore hourly chart rebuild and current-category reclassification; propagate MongoDB cursor errors instead of swallowing them as EOF; run a crypto E2E self-test at startup and fail closed on encryption config errors.
- Deduped icon requests under StrictMode, lazily initialized the live-count store, added a11y to the custom-range button, and removed animation-less will-change from app rows.
- Hid scrollbars by design and defaulted the category assignment tab to "assigned" with a restyled segmented control.
- Persisted app icons to a portable `icons` directory beside the databases: running processes are re-extracted fresh so icon changes self-heal, closed apps fall back to sanitized cached PNGs, and deleting the directory is the whole invalidation story; never-seen apps still show letter avatars.
- Throttled the foreground-time fetch to the 30s data grain instead of refiring a full IPC round trip plus six queries on every typing revision; the report view stays live because it owns the key counts.
- Warmed up the whole theme: light backgrounds moved from blue-gray to warm gray and dark backgrounds from blue-black to ink black-gray; the floating panel cards and app/session overview strips now share that warm palette with the input heatmap's colorful low-saturation ramp on black keys.
- Extracted the low–high heat legend into a shared component and surfaced it on the overview keyboard card next to the full-heatmap link; the mouse-button zone now sits directly on the panel without gradient chrome.
- Fixed the live key counts painting the browser's native tooltip next to the themed one by routing updates through the data-tip system, and gave the foreground category connection a busy timeout so assignments no longer fail with an immediate SQLITE_BUSY when they land on a 30s rollover.

## [3.1.0]

- Release builds now target the generic x86-64 baseline (no more `target-cpu=native`), so the published exe and installer run on any 64-bit CPU; the v3.0.0 artifacts contained AVX-512 instructions from the CI runner and crashed with 0xc000001d on consumer CPUs without it.
- CI now disassembles the built binary and fails the release if any AVX-512 (zmm/k) instruction is present, guarding the portable baseline for future releases.
- Portable storage: config.json and logs now live beside the executable and all databases (monitor.sqlite, activity.sqlite, fallback.sqlite) live in the sibling `db` directory; on first run the old `%APPDATA%/top.keymouse.monitor` databases are copied (never deleted) into `db`, and crash.log moves there too.
- Added a boot-autostart switch in preferences backed by the per-user HKCU Run entry; entries launch with `--tray` so login never flashes a window and requires no elevation.
- Floating overview polish: shrank and compacted key-cap counts to four characters, fixed mouse hotzone pulse shifting and layout metrics, and made the input heatmap display-only without disabled styling.
- Fixed impossible app input intensity values and switched the sort dropdown to the theme-native control.

## [3.0.0]

- Update per-key numbers on authoritative release counts through a separate bounded 8ms IPC stream and targeted text patches; keep chart refresh coalesced, animations optional, historical ranges isolated, slow reports revision-safe, and tray subscriptions dormant.

- Default Raw Input now handles both keyboard and mouse; preserve release-based totals and press-based optional feedback without a timeout-prone keyboard LL hook.
- Detect unsupported low-integrity launches and actual SQLite write failures before collection; add read-only `--diagnose` and permission status without auto-elevation or ACL changes.
- Keep full JSON backup available after save failure by overlaying live full-day snapshots and pending minute deltas, without double-counting partially saved days or clearing pending input.
- Embed and retain the tray icon explicitly; native smoke verification checks actual Shell registration. Add Menu after right Win and fix browser Backslash feedback mapping.

- Desktop-first Tauri 2 application with local IPC, tray, single-instance wakeup, pause and graceful final save.
- Rebuilt the six-screen workspace with compact charcoal and light glass themes with muted pastel accents, continuous glass-transparency control, reduced motion and explicit demo-only browser preview.
- Minute-level local SQLite activity journal, deduplicated active seconds, hourly/daily distribution, equal-range comparisons and input sessions.
- Full keyboard heatmap with Esc/F keys in the main area, a second navigation row, side-by-side numeric keypad and silhouette mouse, plus a compact two-row key ranking; searchable app rankings, full JSON backup/restore and CSV reports.
- Upgraded application and session analytics with top-three concentration, per-app input fingerprints, active-time versus volume comparison, inputs-per-active-minute ranking, session-duration distribution and session start-hour distribution.
- Added a frameless always-on-top overview panel with a dedicated read-only route, draggable glass title bar, compact live metrics, trend, a multi-hue main-keyboard heatmap, a single-row mouse-button and four-way scroll strip, top keys and top apps, plus launch entry points in the main window and tray menu.
- Expanded the palette beyond blue/mint with peach, lavender and rose accents across charts, metrics and interactive states; strengthened light/dark frosted-glass fills, tinted ambient backgrounds, insets and edge highlights.
- Refined the floating panel into a single-row integrated header with today/7-day/30-day switching, moved the full-workspace action into that row, and removed the redundant footer. Left-clicking the tray now opens the floating panel while the context menu still opens the full app.
- Unified date/export/restore/quit dialogs with aligned close controls, glass backdrops and clearer form fields; capped long session timelines to an internal scroll region.
- Reduced the floating panel from 640px to 440px wide with container-responsive two-column metrics and app cards while retaining the single-row mouse heat strip.
- Removed the main window system title bar and merged breadcrumb, status, drag area and custom window controls into the dashboard surface; unified every in-app brand mark with the packaged purple/cyan keyboard-mouse application icon.
- Replaced frontend polling with throttled Tauri change events, debounced report refresh, hidden-window suspension and panel teardown on close; movement-only raw input packets are discarded before attribution.
- Added a persistent frosted-glass toggle that removes all backdrop blur and grain when disabled, and corrected the reduced-motion switch selected state.
- Fixed unsaved input at midnight, application totals on restart, and save retry/acknowledgment without losing concurrent input.
- Kept existing daily SQLite/MongoDB compatibility; new minute data remains local and is included in desktop backups.

# Changelog

## [Unreleased]

- (todos) 清单新增框可勾选“保存并加入我的今天”：仅无截止日期的新待办可用，创建并刷新后以返回 ID 加入本地选择，不改 todos.json、截止日期或 IPC。
- (todos) 「我的今天」支持上移/下移手动排序，顺序只保存在 localStorage；不改动截止日期、todos.json 或 IPC。

- :zap: [desktop]: destroy closed WebViews and recreate on demand; release UI report caches/subscriptions in tray mode; add `--tray` startup and limit async worker count.
- :zap: [collector]: save only while dirty, skip clean database rewrites, avoid paused-input notifications, and read raw mouse packets with one system call.
- :sparkles: [ui]: add optional press-based keyboard/mouse feedback, bounded IPC batches and per-key finite animations; preserve release-based statistics and reduced-motion preferences.

- :memo: [docs]: document the three /api/daily-* endpoints, the
  backup/fallback/sync (E2E) config sections, the host bind option and the
  current project structure; correct the export description

- :bug: [crypto]: propagate CNG SHA256 failures as errors instead of silently
  continuing with an all-zero integrity hash

- :lock: [release]: pin all GitHub Actions to commit SHAs and attach a
  sha256sums.txt manifest to release artifacts

- :bug: [listener]: replace \static mut\ hook/callback state in the native
  backend with OnceLock + AtomicPtr, eliminating undefined behavior and
  aligning with the rawinput backend

- :bug: [mongodb]: propagate cursor errors in daily-summary range queries
  instead of silently returning truncated results

- :bug: [sqlite]: log and degrade on ALTER TABLE failure instead of panicking;
  keep unwinding panics so a failed save can never skip the graceful final
  save

- :lock: [server]: bind 127.0.0.1 by default and remove the permissive CORS
  layer — the API is unauthenticated and serves sensitive keystroke stats

- :bug: [database]: propagate DB write errors to callers (logged instead of
  silently dropped), mirror JSON imports into the fallback/backup backend so
  failover cannot lose imported history, and reject unknown \mode\ values on
  import instead of silently overwriting

- :lock: [config]: exit with an error when \config.json\ exists but cannot be
  read or parsed — silently falling back to defaults could point persistence at
  a different backend than the user configured; add \host\ bind option
  (default W.0.0.1\)

- :sparkles: [database]: wide-table storage for SQLite and MongoDB plaintext —
  one row/doc per day, one `c{n}`/`m{n}` column per key; keyboard and mouse
  live in separate column spaces and never collide, with a single global
  label↔column mapping table as the source of truth
- :sparkles: [database]: stable labels for unknown virtual-key codes and mouse
  buttons — deterministic and reversible, each unknown gets its own column
- :recycle: [database]: remove all legacy DB-format migrations — old nested /
  long storage layouts enter only through the JSON import interface, which
  keeps label compatibility (`mouse_*`, `cmd_r`, `media_next`, `scroll_*_dir`)
  so historical exports import without data loss
- :sparkles: [stats]: per-application (keys/clicks) accumulation with
  foreground-process attribution, `/api/daily-app-stats`, and top-apps ranking
- :zap: [stats]: capture peak KPS/CPS and classify keys vs clicks, re-arm hooks
  on resume
- :lock: [database]: E2E secure sync — AES-256-GCM encryption via Windows CNG,
  revision guard, per-day peak summary, sync-on-start and startup self-test
- :sparkles: [database]: SQLite primary with remote MongoDB backup — dirty-date
  incremental sync on reconnect, `sync_on_start` + `target` config
- :sparkles: [ui]: heatmap, daily-trend chart, center-slider page switch,
  slider toggles, i18n, live/history mode with date pickers defaulting to today
- :sparkles: [ui]: count tooltips with full value and K/M/B abbreviation;
  right-side mouse buttons (`m_unknown_3/4`), repositioned horizontal scroll
- :bug: [frontend]: fix `API_URL` resolving to `window.location.origin` when
  served from a static file server — remove protocol/host check so the default
  `http://127.0.0.1:5000` is used instead
- :wrench: [build]: aggressive release profile; `start.bat` locates the backend
  exe under `target\` instead of `dist\` and waits for the Mongo connect;
  add `build-dist.bat` + `npm run dist` scripts to assemble a self-contained
  `dist\` folder from the release build
- :bug: [database]: harden wide-table init — drop the legacy NOT NULL `data`
  column so wide-table INSERTs (live stats / JSON import) never fail, and
  guard `ensure_columns` against duplicate names and a stale column cache
- :recycle: [log]: replace `tracing-appender` with custom rolling writer so
  rotated logs follow `{stem}.{date}.{ext}` instead of `{name}.{date}`

## [2.3.0]

### Features

- (export) streaming JSON export with reactive SSE progress — replaces
  loading-all-into-memory with per-cursor streaming via `write_json_str`;
  adds date-range filtering, percentage-boundary progress updates, and a
  frontend progress bar driven by `EventSource` — [`b5fde52`](https://github.com/muutot/keymouse_monitor/commit/b5fde52)
- (export) per-session progress channels — replace the single global watch
  channel with `HashMap<session_id, watch::Sender>` so multiple browser tabs
  run independent exports without cross-tab interference; `SessionGuard`
  cleans up on disconnect — [`948e2d0`](https://github.com/muutot/keymouse_monitor/commit/948e2d0)
- (export,api) stop progress poller early when no SSE receivers — avoids
  spinning when nothing is subscribed — [`aec825a`](https://github.com/muutot/keymouse_monitor/commit/aec825a)

### Bug Fixes

- (api) fix date-range validation false positive when only `start` is
  provided — old code compared the literal `"有效日期"` against `""`, always
  returning a 400 error even for valid single-bound requests — [`e64ea8d`](https://github.com/muutot/keymouse_monitor/commit/e64ea8d)
- (timer) fix deadlock in automatic reconnect block — scope the
  `parking_lot::Mutex` guard so it drops before the second `db.lock()`,
  preventing deadlock on the non-reentrant mutex — [`e64ea8d`](https://github.com/muutot/keymouse_monitor/commit/e64ea8d)
- (main) log final-save error via `terror!()` instead of silently discarding
  the `JoinError` from `spawn_blocking` — [`9b463aa`](https://github.com/muutot/keymouse_monitor/commit/9b463aa)
- (sqlite) fix single-date-bound export crash — match all four (start,end)
  date combinations instead of both-or-nothing so `COUNT(*)` SQL always
  matches the params passed; change total from `i64` to `u64` with `.max(0)`
  to prevent negative `COUNT(*)` from wrapping — [`99a0254`](https://github.com/muutot/keymouse_monitor/commit/99a0254)
- (sqlite,database) validate table name on startup to prevent SQL injection
  via config; reject negative u64 counts and bad dates in `import_from_json`
  for both backends — ([`d108615`](https://github.com/muutot/keymouse_monitor/commit/d108615), [`99a0254`](https://github.com/muutot/keymouse_monitor/commit/99a0254))
- (api) fix import not updating in-memory today data when the record exists
  but has no key counts — narrows `data.write()` lock scope to only cover
  the today-data update, avoiding unnecessary lock contention — [`5626867`](https://github.com/muutot/keymouse_monitor/commit/5626867)

### Refactoring

- (database) deduplicate `write_json_str` and export-progress helpers into `mod.rs` —
  eliminates 32 lines of identical code in SQLite/MongoDB backends — [`d6eb5c0`](https://github.com/muutot/keymouse_monitor/commit/d6eb5c0)
- (core) migrate from `std::sync::Mutex` to `parking_lot::Mutex` in `main.rs`
  and `api.rs` to eliminate lock poisoning and redundant `.unwrap()` calls
  on lock — [`d9d5b86`](https://github.com/muutot/keymouse_monitor/commit/d9d5b86)
- (rawinput) replace `static mut CB` with `OnceLock`; remove unused
  `KEYBOARD_HOOK` static; shrink `unsafe {}` to FFI calls only; add missing
  `# Safety` doc to `read_raw_input` — [`d108615`](https://github.com/muutot/keymouse_monitor/commit/d108615)

### Performance

- (core) add 50ms debounce to SSE handler to coalesce rapid key events into
  a single push, reducing frontend rendering load during bursts — [`d9d5b86`](https://github.com/muutot/keymouse_monitor/commit/d9d5b86)
- (export,mongodb) switch from `find()` to `aggregate($match+$sort)` with
  `allow_disk_use(true)` and `batch_size(5000)` for better Atlas
  compatibility and reduced memory pressure — [`b5fde52`](https://github.com/muutot/keymouse_monitor/commit/b5fde52)
- (build) switch release profile from `opt-level = "z"` to `opt-level = 3` for
  faster runtime execution — [`cc6c8e9`](https://github.com/muutot/keymouse_monitor/commit/cc6c8e9)

### Chores

- (config) log IO error via `twarn!()` when `config.json` read fails, instead of
  silently falling back to defaults — [`d9d5b86`](https://github.com/muutot/keymouse_monitor/commit/d9d5b86)
- (lint) fix clippy warnings — add `BenchFn` type alias in mouse_bench for
  `type_complexity`, remove redundant `.trim()` in changelog_fmt — [`cc6c8e9`](https://github.com/muutot/keymouse_monitor/commit/cc6c8e9)
- (readme) fix stale `src/maps.rs` → `common/src/maps.rs` path — [`cc6c8e9`](https://github.com/muutot/keymouse_monitor/commit/cc6c8e9)
- (changelog_fmt) relax format test assertion to `formatted_errs <= original_errs`,
  making the test resilient to the current checked-in CHANGELOG state — [`5626867`](https://github.com/muutot/keymouse_monitor/commit/5626867)

## [2.2.0]

### Features

- (frontend) make `API_URL` configurable —accept `?api=http://host:port` query
  parameter, fall back to `window.location.origin`, then to the legacy
  `http://127.0.0.1:5000` — —[`600572f`](https://github.com/muutot/keymouse_monitor/commit/600572f)

### Bug Fixes

- (build) restore icon embedding —`build.rs` was moved to `scripts/` but `Cargo.toml`
  was missing `build = "scripts/build.rs"`, so Cargo never ran the icon generation
  script — —[`f28c34c`](https://github.com/muutot/keymouse_monitor/commit/f28c34c)
- (frontend) exponential backoff on SSE reconnect —1s, 2s, 4s, 8s, 16s, 30s (capped)
  with jitter instead of a fixed 3s retry — —[`600572f`](https://github.com/muutot/keymouse_monitor/commit/600572f)
- (main) report the bound address on `TcpListener::bind` failure for easier diagnosis
  — —[`f4ddeb0`](https://github.com/muutot/keymouse_monitor/commit/f4ddeb0)
- (database) propagate `import_from_json` errors —previously the API returned 200 OK
  even when the import silently failed — —[`f4ddeb0`](https://github.com/muutot/keymouse_monitor/commit/f4ddeb0)
- (mongodb) replace `panic!` on URI parse failure with graceful fallback —boots with
  placeholder client, retries on each save — —[`f4ddeb0`](https://github.com/muutot/keymouse_monitor/commit/f4ddeb0)

### Refactoring

- (listener) replace `&str` listener kind with typed `ListenerKind` enum —typo'd values
  no longer silently fall through, new backends force compile errors at call sites — —[`7d31c15`](https://github.com/muutot/keymouse_monitor/commit/7d31c15)
- (main) replace `OS_SHUTDOWN` 200 ms busy-poll with `tokio::sync::Notify` —eliminates
  5 wake-ups/sec from the polling loop — —[`f4ddeb0`](https://github.com/muutot/keymouse_monitor/commit/f4ddeb0)

### Performance

- (api) push deltas over SSE instead of full snapshots —each event after the first
  carries only changed keys; first reconnect event is still a full snapshot — —[`166d785`](https://github.com/muutot/keymouse_monitor/commit/166d785)
- (database) batch SQLite writes inside transactions —`upsert_day_stats` and
  `merge_incremental_stats` wrap statements in `BEGIN閳ヮ毄OMMIT`, collapsing multiple
  fsyncs into one per save — —[`3dece69`](https://github.com/muutot/keymouse_monitor/commit/3dece69)
- (data) stop cloning the full snapshot on every save tick —`SaveResult` carries only
  the delta plus yesterday snapshot on rollover — —[`3dece69`](https://github.com/muutot/keymouse_monitor/commit/3dece69)
- (database) fix N+1 query in `import_from_json` Merge mode —single `WHERE date IN (—`
  instead of per-date lookups — —[`3dece69`](https://github.com/muutot/keymouse_monitor/commit/3dece69)
- (database) emit compact JSON from export —streams raw string without round-trip
  through `serde_json::Value`; `?pretty=true` re-enables formatting — —[`c6c2d58`](https://github.com/muutot/keymouse_monitor/commit/c6c2d58)
- (listener) skip `WM_MOUSEMOVE` conversion in native backend —`msg_to_event` returns
  `None` instead of constructing discarded `MouseMove` events — —[`a78d637`](https://github.com/muutot/keymouse_monitor/commit/a78d637)

### Chores

- (config) remove unused `use_server_aggregation` field — —[`fb4d13b`](https://github.com/muutot/keymouse_monitor/commit/fb4d13b)
- (scripts) add `changelog_fmt` Rust crate —`format-changelog` and `check-changelog`
  binaries — —[`b88c4ce`](https://github.com/muutot/keymouse_monitor/commit/b88c4ce)
- (skills) add `branch-diff-review` skill for reviewing branch/tag diffs — —[`1fd79e0`](https://github.com/muutot/keymouse_monitor/commit/1fd79e0)
- (listener) silence `clippy::wildcard_imports` on FFI blocks — —[`afe3c4f`](https://github.com/muutot/keymouse_monitor/commit/afe3c4f)
- (core) clean up new clippy warnings — —[`ce1930d`](https://github.com/muutot/keymouse_monitor/commit/ce1930d)

## [2.1.1]

### Features

- (cli) add `-h`/`--help` to all 4 binaries — —[`d0de40a`](https://github.com/muutot/keymouse_monitor/commit/d0de40a)

### Bug Fixes

- (frontend) fix SSE status stuck on "濮濓絽婀柌宥堢箾" —add `onopen` to reset on reconnect — —[`7ccb9eb`](https://github.com/muutot/keymouse_monitor/commit/7ccb9eb)
- (frontend) fix export/import/version using relative URLs —use `${API_URL}` prefix so
  they work from external static hosting — —[`cc849b8`](https://github.com/muutot/keymouse_monitor/commit/cc849b8)

### Chores

- (changelog) rewrap all entries at 88 display chars (hash links count as 0) — —[`498ad19`](https://github.com/muutot/keymouse_monitor/commit/498ad19)
- (build) consolidate build scripts into `scripts/` directory; add `exe/` to
  `.gitignore` — —[`8d1c295`](https://github.com/muutot/keymouse_monitor/commit/8d1c295)

## [2.1.0]

### Features

- (db) add `update_mode` config (`diff`/`full`) for periodic saves —`diff` sends only
  changed keys, `full` sends snapshot — —[`2156081`](https://github.com/muutot/keymouse_monitor/commit/2156081)
- (db) add MongoDB backend with SQLite fallback —auto-retry on local SQLite on failure,
  sync data back on reconnect — —[`748a544`](https://github.com/muutot/keymouse_monitor/commit/748a544)

### Refactoring

- (core) extract `keymouse-common` and `keymouse-rawinput` library crates —tools and
  main binary now depend on shared crates; raw input logic (window creation, device
  registration, raw data reading) moved to reusable library —(, , ) —([`e22ad9f`](https://github.com/muutot/keymouse_monitor/commit/e22ad9f), [`31aec76`](https://github.com/muutot/keymouse_monitor/commit/31aec76), [`47d22ed`](https://github.com/muutot/keymouse_monitor/commit/47d22ed))

### Chores

- (ci) update release workflow and gitignore — —[`1bc9b53`](https://github.com/muutot/keymouse_monitor/commit/1bc9b53)
- (workflow) replace githook-based auto-changelog with `[Unreleased]`-section workflow
  — commits write macro summaries into CHANGELOG.md —(, , , ) —([`1325675`](https://github.com/muutot/keymouse_monitor/commit/1325675), [`ca2b3b7`](https://github.com/muutot/keymouse_monitor/commit/ca2b3b7), [`924fa2d`](https://github.com/muutot/keymouse_monitor/commit/924fa2d), [`72d12cd`](https://github.com/muutot/keymouse_monitor/commit/72d12cd))
- (changelog) reformat all historical entries to description-first format — —[`eeed664`](https://github.com/muutot/keymouse_monitor/commit/eeed664)

## [2.0.1]

### Bug Fixes

- (rawinput) hardcode X1/X2 button number instead of usButtonData —fixes side buttons
  on systems where usButtonData is always 0 — —[`867b043`](https://github.com/muutot/keymouse_monitor/commit/867b043)

### Features

- (key_viewer) add `--rawinput` / `-r` mode for testing raw input events — —[`867b043`](https://github.com/muutot/keymouse_monitor/commit/867b043)

### Refactoring

- (imports) group imports and remove fully-qualified std paths — —[`ec050a2`](https://github.com/muutot/keymouse_monitor/commit/ec050a2)

### Chores

- (changelog) add commit links and remove date from version title — —[`dc16dc4`](https://github.com/muutot/keymouse_monitor/commit/dc16dc4)

## [2.0.0]

### Features

- upgrade dependencies to latest major versions (axum 0.7—.8, mongodb 2—, rusqlite
  0.31—.40, tower-http 0.5—.7, windows-sys 0.52—.61) and fix Windows null pointer
  safety — —[`d4e85eb`](https://github.com/muutot/keymouse_monitor/commit/d4e85eb)
- (log) replace `println`/`eprintln` with tracing-based logging system —configurable
  level, file output with daily rotation, optional console — —[`474760b`](https://github.com/muutot/keymouse_monitor/commit/474760b)
- (build) auto-generate and embed app icon from SVG via `resvg`, plus UI fixes — —[`cf3f507`](https://github.com/muutot/keymouse_monitor/commit/cf3f507)
- (core) add graceful shutdown via `tokio::signal::ctrl_c()`, configurable DB
  collections (`SQLite` table / `MongoDB` collection), and safe raw input read via
  `read_unaligned` — —[`a599ec0`](https://github.com/muutot/keymouse_monitor/commit/a599ec0)
- (ui) add export format selector (nested/flat) — —[`c471178`](https://github.com/muutot/keymouse_monitor/commit/c471178)
- (ui) add loading overlay with progress bar for history query — —[`873a194`](https://github.com/muutot/keymouse_monitor/commit/873a194)
- (ui) add export format modal with polished form controls — —[`ad973c4`](https://github.com/muutot/keymouse_monitor/commit/ad973c4)
- (ui) add export data button — —[`e0ef5d2`](https://github.com/muutot/keymouse_monitor/commit/e0ef5d2)
- (api) include import duration in response — —[`8e2c69d`](https://github.com/muutot/keymouse_monitor/commit/8e2c69d)

### Bug Fixes

- (windows) resolve config/log paths relative to exe directory instead of CWD; fix
  console shutdown via `SetConsoleCtrlHandler` — —[`4fd7d61`](https://github.com/muutot/keymouse_monitor/commit/4fd7d61)
- (shutdown) resolve hangs, panics and SSE drain during graceful shutdown —
  `spawn_blocking` for MongoDB `rt.block_on`, `process::exit(0)` to avoid
  `MongoBackend.rt` drop panic — —[`fa4b71e`](https://github.com/muutot/keymouse_monitor/commit/fa4b71e)
- (shutdown) replace `timer_task.abort()` with cooperative watch-channel shutdown to
  prevent deadlock on `data.write()` lock during final save — —[`551b30e`](https://github.com/muutot/keymouse_monitor/commit/551b30e)
- (ui) prevent top-N flicker on page refresh —add placeholder elements, `serde(rename)`
  for MongoConfig camelCase, dynamic `VERSIONINFO` version — —[`44717d0`](https://github.com/muutot/keymouse_monitor/commit/44717d0)
- (ui) reset `lastLiveData` cache on live refresh to avoid stale display after
  `clearUI()` — —[`ebeb1d1`](https://github.com/muutot/keymouse_monitor/commit/ebeb1d1)
- (timer) prevent burst of rapid saves with `MissedTickBehavior::Skip` —missed ticks
  are dropped instead of firing all at once after delay — —[`7778e63`](https://github.com/muutot/keymouse_monitor/commit/7778e63)
- (data) save data to the day it belongs to (`self.today`) instead of current date
  (`today_str`) —fixes cross-day rollover saving yesterday's data under today's date
  — —[`099a66c`](https://github.com/muutot/keymouse_monitor/commit/099a66c)
- (api) return JSON error responses instead of plain text — —[`2f992d6`](https://github.com/muutot/keymouse_monitor/commit/2f992d6)

### Refactoring

- (db) flat storage model `(date, key, count)` for MongoDB and SQLite —auto-migration
  from old nested format on startup, import accepts both formats, export supports
  `?format=nested|flat` — —[`abd3d3d`](https://github.com/muutot/keymouse_monitor/commit/abd3d3d)

### Performance

- minimize `RwLock` hold time during save —`prepare_save()` does in-memory work under
  lock (microseconds), then releases before `upsert_day_stats()` — —[`b332834`](https://github.com/muutot/keymouse_monitor/commit/b332834)
- (db) batch import operations to reduce network round-trips —MongoDB: 3 round trips
  instead of 2N; SQLite: single transaction with cached prepared statement — —[`b4fbed1`](https://github.com/muutot/keymouse_monitor/commit/b4fbed1)
- avoid `base_counts` clone on save —use `drain()` for in-place merge; skip aggregation
  for history query (fetch docs + client-side sum is faster for typical <365 documents)
  — —[`f22359c`](https://github.com/muutot/keymouse_monitor/commit/f22359c)
- (mongodb) restore server-side aggregation for range queries —better than client-side
  sum for large date ranges due to smaller network payload — —[`8261821`](https://github.com/muutot/keymouse_monitor/commit/8261821)

### Chores

- (ui) skip refresh if already in live mode —prevents unnecessary SSE connection
  restart — —[`9429e1a`](https://github.com/muutot/keymouse_monitor/commit/9429e1a)
- (api) log import duration to terminal — —[`24198f0`](https://github.com/muutot/keymouse_monitor/commit/24198f0)
- (mongodb) add timing logs to `get_stats_for_range` — —[`8c7d155`](https://github.com/muutot/keymouse_monitor/commit/8c7d155)
- (mongodb) split iterate into network and process time — —[`1587cc5`](https://github.com/muutot/keymouse_monitor/commit/1587cc5)
- bump version to 1.3.1 — —[`b520d58`](https://github.com/muutot/keymouse_monitor/commit/b520d58)

## [1.3.0]

### Features

- database export/import functionality and MongoDB backend support — —[`ca19d53`](https://github.com/muutot/keymouse_monitor/commit/ca19d53)
- import mode —`ImportMode` enum supporting "overwrite" and "merge" modes with modal UI
  for file selection — —[`8e7f716`](https://github.com/muutot/keymouse_monitor/commit/8e7f716)
- `use_server_aggregation` flag for server-side aggregation in SQLite and MongoDB
  backends — —[`6fb6e5d`](https://github.com/muutot/keymouse_monitor/commit/6fb6e5d)
- version endpoint (`/api/version`) and update project version to 1.3.0 (Cargo.toml,
  version file, version badge in `index.html`) — —[`2a02d68`](https://github.com/muutot/keymouse_monitor/commit/2a02d68)
- parallel benchmarking, auto-stimulation, and JSON output —CLI options for
  `mouse_bench` — —[`0bd6326`](https://github.com/muutot/keymouse_monitor/commit/0bd6326)
- (listener) Raw Input —stack buffer allocation, direct message loop, no
  `DispatchMessage` —bypasses `TranslateMessage` + `DispatchMessage` for every mouse
  event — —[`79e8b08`](https://github.com/muutot/keymouse_monitor/commit/79e8b08)

### Refactoring

- MongoDB configuration and URI building —`MongoConfig` fields for protocol, SSL, auth
  source, replica set, app name, hosts, connect timeout, server selection timeout — —[`821396b`](https://github.com/muutot/keymouse_monitor/commit/821396b)

## [1.2.0]

### Features

- (listener) Raw Input mouse backend —replaces `WH_MOUSE_LL` with Raw Input (hidden
  window + `WM_INPUT`) using `RIDEV_NOLEGACY`; extract `common.rs` (`CallbackData`,
  `process_event`), `keyboard.rs` (VK閳墵ey mapping); default listener changed to
  "rawinput" on Windows; rewrite README.md with full config/api/CLI docs — —[`a91fe4c`](https://github.com/muutot/keymouse_monitor/commit/a91fe4c)

## [1.1.0]

### Features

- (listener) replace `rdev` with native Windows hooks (`SetWindowsHookEx` —
  `WH_KEYBOARD_LL` + `WH_MOUSE_LL`); add scan code detection for numpad Enter via
  `LLKHF_EXTENDED`; always record stats regardless of frontend state — —[`a05d05f`](https://github.com/muutot/keymouse_monitor/commit/a05d05f)
- (tools) add `key_viewer` binary for key code inspection; skip `MouseMove` events early
  in listener callback — —[`9de7ce7`](https://github.com/muutot/keymouse_monitor/commit/9de7ce7)

### Refactoring

- (listener) split into module folder with `native`/`rdev` backends; add listener config
  field for runtime backend selection — —[`5fd74a8`](https://github.com/muutot/keymouse_monitor/commit/5fd74a8)

## [1.0.0]

### Bug Fixes

- (ui) fix nested CSS bug (flatten sub-rules for plain CSS); optimize JS DOM queries
  with key element cache map at init; optimize Top N —cache 25 elements, `textContent`
  instead of full DOM rebuild; merge duplicate CSS selector blocks — —[`152f9fb`](https://github.com/muutot/keymouse_monitor/commit/152f9fb)

### Performance

- (db) add `PRAGMA synchronous=NORMAL` for better write performance; switch `prepare()`
  to `prepare_cached()` to reuse compiled query plans; remove intermediate `Vec<String>`
  allocation in range query — —[`455de54`](https://github.com/muutot/keymouse_monitor/commit/455de54)

### Refactoring

- optimize maps `Cow<'static, str>` to avoid `String` heap allocation per keypress;
  reduce tokio features (faster compile); simplify timer to fixed 60s interval; replace
  `unwrap` with `expect` for better error messages — —[`37ebc51`](https://github.com/muutot/keymouse_monitor/commit/37ebc51)

### Chores

- (release) generate grouped changelog with commit links, include `index.html` in
  release assets — —[`2a3a5eb`](https://github.com/muutot/keymouse_monitor/commit/2a3a5eb)
- add Python artifacts to `.gitignore`, clean working tree — —[`c94597d`](https://github.com/muutot/keymouse_monitor/commit/c94597d)

## [0.3.0]

### Features

- rewrite entire project from Python to Rust —axum HTTP server, SQLite via `rusqlite`,
  `rdev` for global keyboard/mouse event capture, key/mouse count tracking, live SSE
  updates, configuration management — —[`5e3ffb7`](https://github.com/muutot/keymouse_monitor/commit/5e3ffb7)
- (maps) return owned `String` from key/button mapping functions; add support for
  `Key::Letter` and `Key::Num` variants — —[`ddb9502`](https://github.com/muutot/keymouse_monitor/commit/ddb9502)
- (api) replace polling with SSE for real-time push updates —`/events` SSE endpoint,
  `tokio::sync::watch` channel, EventSource frontend — —[`2f693e9`](https://github.com/muutot/keymouse_monitor/commit/2f693e9)
- (core) replace `Mutex` with `RwLock` for better read concurrency; remove
  `save_threshold` / auto-save-on-threshold; add comprehensive unit tests for
  `MonitorData`, `Database`, and key/mouse mapping functions — —[`108658a`](https://github.com/muutot/keymouse_monitor/commit/108658a)

### Bug Fixes

- (ci) update release trigger from `rust-rewrite` to `main` — —[`b466420`](https://github.com/muutot/keymouse_monitor/commit/b466420)

### Performance

- (sse) replace 200ms polling in SSE handler with push-based event streaming via
  `tokio::sync::watch` channel; add `SseConnectionGuard` to skip processing when no
  clients connected — —[`2a8e680`](https://github.com/muutot/keymouse_monitor/commit/2a8e680)

## [0.2.0]

### Features

- (frontend) migrate live updates from polling (`fetchLiveUpdate`) to SSE
  (`EventSource`) —add `/events` endpoint with async event-driven push; add
  `on_increase` callback; add `--console` / `-c` CLI flag; improve mouse button mapping;
  fix scroll direction key names; add missing key mappings; add `vk_` fallback for
  unmapped keys; clean up `.gitignore` — —[`cab79c2`](https://github.com/muutot/keymouse_monitor/commit/cab79c2)

## [0.1.0]

### Features

- (monitor) add mouse scroll event support and redesign mouse UI — —[`d6df2f8`](https://github.com/muutot/keymouse_monitor/commit/d6df2f8)
- (ui) add SVG logo, favicon, and update `.gitignore` — —[`3d921e6`](https://github.com/muutot/keymouse_monitor/commit/3d921e6)
- isHistory flag and optimize live and history data updates — —[`906b8ca`](https://github.com/muutot/keymouse_monitor/commit/906b8ca)
- timer and scheduled tasks for periodic data saving — —[`5b1f9de`](https://github.com/muutot/keymouse_monitor/commit/5b1f9de)
- Top N module to display most frequent keys — —[`a789d3f`](https://github.com/muutot/keymouse_monitor/commit/a789d3f)

### Refactoring

- (ui) use external favicon, expand mouse visual, and add scroll direction zones — —[`796187b`](https://github.com/muutot/keymouse_monitor/commit/796187b)
- switch to `on_release` for keyboard listener and refactor key name extraction — —[`05e0e73`](https://github.com/muutot/keymouse_monitor/commit/05e0e73)
- refactor settings to use `Config` class and load from JSON file — —[`3dd90db`](https://github.com/muutot/keymouse_monitor/commit/3dd90db)
- (monitor) rename the timed task method name — —[`e668b4a`](https://github.com/muutot/keymouse_monitor/commit/e668b4a)
- update key styles and add padding for better readability — —[`e490ae4`](https://github.com/muutot/keymouse_monitor/commit/e490ae4)
- update port and dependencies, refactor monitor logic — —[`d513a5c`](https://github.com/muutot/keymouse_monitor/commit/d513a5c)

### Chores

- (project) initialize key-monitor — —[`59351f3`](https://github.com/muutot/keymouse_monitor/commit/59351f3)
- change `run_timer` to use non-repeating timer and update `Timer` class — —[`6f1d41b`](https://github.com/muutot/keymouse_monitor/commit/6f1d41b)
- (ci) add GitHub Actions release workflow and version file — —[`4d6a3c4`](https://github.com/muutot/keymouse_monitor/commit/4d6a3c4)
