# FlowDesk v4.1.0

> 偏好设置新增可直接查看并修改 `config.json` 全部配置项的「高级配置」页签、托盘左键单击/双击行为可配置、网络流量页顶部汇总合并为四列；同时集中修复前台时长采样、导入备份同步与待办持久化的边界问题，并带来报告缓存、网络流量与待办页的多项性能优化，以及前台图表的键盘与读屏支持。
>
> Released: 2026-12-31

---

## 偏好设置与桌面

- **偏好设置新增「高级配置」页签** — 可直接查看与修改 `config.json` 的全部配置项（监听方式、保存周期、网络采样、活动归档、SQLite 与备份、MongoDB 连接、端到端加密同步、日志、兼容 API 服务）：保存前按启动规则校验（SQLite 表名合法性与保留字/`sqlite_` 前缀、路径合法性、枚举值、数值范围、日志大小关系、MongoDB 数据库名与主机项保留字符、只含空白的同步口令与 API 令牌等）并逐字段提示错误，以 `config.json.tmp` 原子替换写入，便携模式保持私有权限与相对路径不变；存在未完成的 `sync_journal.json` 时禁止修改数据库目标、备份/回退设置或同步设备标识（按日志记录的目标身份精确判断，不影响非活动字段）；若旧进程在切换目标后仍写入旧目标的同步日志，下次启动会将其备份为 `sync_journal.previous-target*.json` 后以新目标启动，避免启动被拒绝或丢失未同步记录；所有修改需重启 FlowDesk 后生效。 | [`e7a77d0d`](https://github.com/muutot/FlowDesk/commit/e7a77d0d)
- **托盘左键单击与双击行为可配置** — 偏好设置 → 启动与系统配置可分别开启「托盘左键单击打开悬浮总览」（默认开启）与「托盘左键双击打开主界面」（默认关闭），设置保存在数据目录的 `tray-settings.json`；两项同时开启时单击等待系统双击间隔后触发，双击取消待处理单击并吞掉 Windows 的尾部释放事件，右键与菜单操作取消待处理的单击；新增 `get_tray_settings` / `set_tray_settings` IPC 命令，托盘点击由事件驱动的独立线程串行处理，空闲时不轮询。 | [`da09cd47`](https://github.com/muutot/FlowDesk/commit/da09cd47)
- **主窗口启动与窗口几何修复** — 主窗口不再在启动早期（数据库/单实例初始化前）被 Tauri 自动创建，创建失败或 WebView2 不可用时不再 panic，改为启动成功后再按模式手动创建/显示（托盘模式不创建，非交互冒烟创建隐藏窗口）；恢复窗口时同时按逻辑最小尺寸 900×680（仅放得下时生效）与显示器尺寸收敛宽高，再按收敛后的宽高把位置夹回显示器范围，避免保存矩形在较小或已断开的显示器上溢出；概览面板首次打开不再以最小化主窗口的 (-32000,-32000) 恢复坐标作为停靠锚点，改为优先使用主窗口实时矩形、最后普通矩形记录，再回退到鼠标所在显示器或主显示器。 | [`d5ba5e4e`](https://github.com/muutot/FlowDesk/commit/d5ba5e4e) [`4c1f7f35`](https://github.com/muutot/FlowDesk/commit/4c1f7f35) [`e48fddab`](https://github.com/muutot/FlowDesk/commit/e48fddab)

## 网络流量

- **网络流量页顶部汇总合并为四列** — 移除第二排「今日/所选时段/本月/累计」汇总卡片，保留下载速度、上传速度与所选时段卡片，并将「累计」卡片移入第一排第四列；所选时段卡片标题跟随顶部日期选择显示对应标签（今天/本周/本月/近 7 天/近 30 天/自定义），数值直接取报表的所选时段合计并继续计入实时今日流量（超过一年的请求即使生效起点收缩到一年内也不会显示 0 B）。 | [`e8d99461`](https://github.com/muutot/FlowDesk/commit/e8d99461)
- **悬浮总览网络流量与时段栏布局** — 「网络流量」区块的所选时段下载、上传与合计三项改为沿整行左右分散对齐（首项贴左、末项贴右，不再整体左对齐留空；窄宽度下仍可自动换行）；悬浮总览顶部时段栏在最小窗口宽度（400px）下保持单行不换行，时段按钮改用去掉「近」字的紧凑标签（7 天 / 30 天）并收窄最小宽度，右侧日期范围改为靠右对齐。 | [`501eb0d1`](https://github.com/muutot/FlowDesk/commit/501eb0d1) [`4ee1a1ea`](https://github.com/muutot/FlowDesk/commit/4ee1a1ea)
- **跨日切换与导入保留已存日流量** — 时钟回退或回到旧日期时先从 `network.sqlite` 读取目标日已存总量并与未刷新的 parked 行合并作为基准，避免用仅含新日增量的总量覆盖历史字节；导入备份时在同一个 SQLite 事务内先落库未刷新的内存行，再执行 Merge/Overwrite 并返回今日行，Overwrite 仍只替换备份中出现的日期，失败时保留 pending 行且导入错误路径会唤醒网络采样。 | [`ce01e6f9`](https://github.com/muutot/FlowDesk/commit/ce01e6f9)
- **长区间网络流量每日序列判定** — 生效起点（范围内最早有流量日期）与结束日相距不超过 366 天时正常返回每日行，期间图表、每日明细与区间合计恢复；生效跨度超过一年仍只返回汇总，与键鼠报表及前端 `isOverOneYear` 判定一致。 | [`be38c0ad`](https://github.com/muutot/FlowDesk/commit/be38c0ad)
- **网卡选择设置原子写入** — `network-settings.json` 改为写入同目录 `.tmp` 文件并 `sync_all` 后原子重命名替换，写入或重命名失败时清理临时文件并保留原设置，避免写入中途崩溃或断电留下截断 JSON 后静默回退到自动选择。 | [`8e1af7bc`](https://github.com/muutot/FlowDesk/commit/8e1af7bc)
- **演示数据与请求失败状态修复** — 网络流量演示数据的最近历史不再循环多生成今天之后的 10 个未来日期，「累计」卡片严格等于今天前 119 天至今天之和；网络报告请求失败时清空旧报告并显示错误/重试，切换演示/实时或日期范围时立即隐藏旧键数据并忽略迟到响应，不再继续显示旧实时状态、网卡控件或演示数据。 | [`a42cf296`](https://github.com/muutot/FlowDesk/commit/a42cf296) [`11d60fc8`](https://github.com/muutot/FlowDesk/commit/11d60fc8)

## 待办与会议

- **待办详情未保存修改的统一离开守卫** — 上一条/下一条、父项/子项、关联会议跳转或关闭（X、Escape、背景点击）都经过同一守卫：写入中一律阻止，干净草稿直接离开，存在未保存修改时先通过确认框提示再放弃；方向键导航同样使用该守卫，详情浮层背景关闭通过组件句柄走同一关闭路径。 | [`3737cbff`](https://github.com/muutot/FlowDesk/commit/3737cbff)
- **待办弹窗接入共享模态焦点契约** — 从待办详情打开有子项删除确认时，确认框改为复用 TodoModal 挂到 body（焦点陷阱、焦点归还、Escape 与背景取消一致），不再渲染在被详情遮罩设为 inert/aria-hidden 的 `#root` 子树内；会议编辑弹窗与「添加关联待办」弹窗同样接入共享模态焦点契约，删除确认组展开/取消时自动移动焦点。 | [`30b171ab`](https://github.com/muutot/FlowDesk/commit/30b171ab) [`c4176d22`](https://github.com/muutot/FlowDesk/commit/c4176d22)
- **待办页签条补齐 ARIA 页签模式** — 抽取共享 `Tabs` 组件统一提供 roving `tabindex`、左右方向键与 Home/End 切换、页签 id 及 `aria-controls`，待办页标题、待办详情四页签与周回顾步骤均接入并为内容区域补充 `tabpanel`；归档页签仍只在点击时按需加载归档列表。 | [`373700a9`](https://github.com/muutot/FlowDesk/commit/373700a9)
- **待办筛选空状态文案** — 空搜索词下切换到无结果的智能视图或保存筛选时，不再显示「没有内容包含「」」，改为按搜索词、智能视图、已完成视图与当前筛选生成对应提示及清除方式；仅在有搜索词时显示搜索无匹配文案。 | [`93f8466e`](https://github.com/muutot/FlowDesk/commit/93f8466e)
- **待办写入移出内存列表锁** — 每次变更不再在持有内存列表锁时全量序列化并重写整表：新增提交锁串行化「读取—决定—持久化—安装」，构建下一份列表后立即释放列表锁，在提交锁下于锁外完成 JSON 序列化与原子替换写盘，成功后再短暂加锁安装并通知订阅者；待办读取与提醒调度不再被整表写盘阻塞。 | [`35dcf39e`](https://github.com/muutot/FlowDesk/commit/35dcf39e)
- **旧版「我的今天」迁移恢复与孤儿修复** — 迁移写入失败或后续 reload 失败不再使 `legacyPending` 永久为真：在后续计划列表加载成功时重试迁移，迁移成功后的跟进 reload 失败则等待下一次成功加载后再解除门禁；加载含悬空 `parent_id` 的待办文件时统一将父项不存在的行提升为顶层并清除排序槽，后续写入恢复正常并持久化修复（导入仍严格拒绝悬空父项）。 | [`c3770648`](https://github.com/muutot/FlowDesk/commit/c3770648) [`5c22c357`](https://github.com/muutot/FlowDesk/commit/5c22c357)
- **「移到顶层」配额只计活跃顶层条目** — 待办摘要新增 `top_level`（仅统计未归档顶层条目），父子选择器与拖拽校验改用后端提供的该值，已归档顶层条目不再占用 500 条配额。 | [`dac2e211`](https://github.com/muutot/FlowDesk/commit/dac2e211)
- **日期校验与导入规范化统一** — 截止日期与计划日期统一校验 10 位 `YYYY-MM-DD` 严格格式并规范化加载时的非规范写法，拒绝 `2026-1-5`、`+2026-01-05` 等输入；待办导入将裁剪后的标题/备注/进展、去重去空白后的标签、规范化重复规则与 `HH:MM:SS` 截止时间、`0` 时长转空以及规范化日期写回条目，加载文件时也先裁剪重复规则；API 日期参数、备份导入、活动归档、前台与网络流量记录统一使用共享的严格日期解析，非法日期在 API 返回 400。 | [`f27e2dde`](https://github.com/muutot/FlowDesk/commit/f27e2dde) [`b01f248d`](https://github.com/muutot/FlowDesk/commit/b01f248d) [`8e4abdf8`](https://github.com/muutot/FlowDesk/commit/8e4abdf8)
- **损坏文件隔离不覆盖旧副本** — 待办与会议损坏隔离优先使用 `.bad`，已被普通文件占用时顺延到 `.bad.1`–`.bad.999`，`.bad` 为目录或无法改名时保持只读并保留原文件，连续损坏会保留多份副本并在健康信息中指向新路径。 | [`b71de112`](https://github.com/muutot/FlowDesk/commit/b71de112)
- **夏令时跳变时会议提醒正文时间** — 会议开始时间落在春季跳变空洞时，提醒按顺延后的真实时刻触发且正文按解析后的开始时间计算（如配置 02:30 显示为 03:30–04:30），回拨日仍取较早实例并显示 01:30–02:30。 | [`70eab406`](https://github.com/muutot/FlowDesk/commit/70eab406)

## 前台时长与统计

- **前台采样边界修复** — 跨过 180 秒空闲阈值后在下一次 5 秒 tick 前恢复输入或切换焦点时，在真实最后输入时刻封口并丢弃空闲尾部；睡眠/休眠唤醒后尚未等到首个 tick 就退出、关机或导入时，按与 tick 一致的 `SLEEP_GAP_SECS` 规则截断睡眠间隔；空会话（启动初始化、备份导入后或空闲关闭后）的首个 tick 从当前 tick 开始计，不再回溯 `last_input`。 | [`02046499`](https://github.com/muutot/FlowDesk/commit/02046499) [`a22dd60d`](https://github.com/muutot/FlowDesk/commit/a22dd60d) [`f63e9691`](https://github.com/muutot/FlowDesk/commit/f63e9691)
- **暂停采集时同步停止前台采样** — 进入暂停在暂停时刻封口当前会话，暂停期间焦点/定时事件不记录也不新开，恢复时从恢复时刻开启当前应用且不回溯暂停区间；运行时在暂停转换点同步前台采样，启动时先创建共享数据锁再构造 Sampler。 | [`7936c10c`](https://github.com/muutot/FlowDesk/commit/7936c10c)
- **焦点解析与订阅写入解耦** — 焦点解析线程只解析句柄并同步更新当前应用缓存，订阅回调按序投递到独立工作线程，慢 SQLite 写入不再拖住后续焦点解析；空闲秒数在事件入口采样并随事件传递；Hook 到解析线程的有界队列满时丢弃最旧待处理事件，确保最新焦点事件不被丢弃且缓存最终收敛。 | [`31c7b380`](https://github.com/muutot/FlowDesk/commit/31c7b380)
- **活动报告大计数不再溢出** — 分钟/小时/每日/应用/会话及各分段合并的计数累加统一改为饱和加法，`Bucket::merge` 与排序键合计同样饱和，避免导入合法大计数时调试构建 panic、发布构建回绕。 | [`fe74da18`](https://github.com/muutot/FlowDesk/commit/fe74da18)
- **会话平均每段活跃口径与空白输入** — 会话页「平均每段活跃」改为完整时段累计活跃秒数除以会话总数（0 段时为 0），不再只用最近返回的 30 段；提前提醒与时长输入仅含空白时不再被存为 0 秒/0 分钟或把未改字段标记为已修改。 | [`92b6789e`](https://github.com/muutot/FlowDesk/commit/92b6789e) [`e231c60b`](https://github.com/muutot/FlowDesk/commit/e231c60b)
- **前台图表键盘与读屏支持** — 柱图每列可键盘聚焦并带含时段、合计与分类明细的 `aria-label`，聚焦/失焦与 Enter/Escape 复用悬停提示卡片；年热力图提供日期范围摘要，每个日期格可聚焦并带日期与时长标签；分类名称与颜色改由当前报表的 `categories_meta` 传入，移除 `setDynamicCategories` 全局状态。 | [`93337ef9`](https://github.com/muutot/FlowDesk/commit/93337ef9)
- **前台读取失败保留上次数据** — 前台时长读取失败时不再清空上次成功报表或只显示「暂无前台占用记录」：保留上次数据并在顶部提示刷新失败，成功后清除错误，切换时段或面板模式时重置，显式刷新时进入加载态；页面区分加载中、错误（带重试）与空状态。 | [`0d0439d1`](https://github.com/muutot/FlowDesk/commit/0d0439d1)

## 数据、同步与导入导出

- **导入与暂停切换串行化** — 导入与网络流量导入统一先持有全局 `operation` 锁，再读取/写入导入日志、暂停采集、执行内部 flush 和数据库/存储替换，暂停/恢复切换同样等待该锁，消除导入与暂停状态竞态。 | [`b0d47059`](https://github.com/muutot/FlowDesk/commit/b0d47059)
- **退出最终结算失败可恢复** — 退出时前台时长与网络流量最终结算失败不再只记录警告并继续退出：在拆除循环前先结算前台会话，任一失败都将退出标记为可恢复错误并恢复暂停状态、前台/网络采样标记与网络采样线程（必要时重启保存循环），等待用户重试退出且重试保持幂等；第二次 flush 失败时同样恢复暂停状态、唤醒网络采样并重启 save loop（若此前存在）。 | [`02fbd307`](https://github.com/muutot/FlowDesk/commit/02fbd307) [`680cd3ab`](https://github.com/muutot/FlowDesk/commit/680cd3ab)
- **导入结果通知与导入日志清理** — 导入成功替换内存快照后通知变更订阅者，使悬浮总览、桌面其他窗口与 SSE 事件立即刷新；失败路径同样通知订阅者并唤醒网络采样，网络导入失败时先恢复暂停状态再传播错误。`clear_import_journal` 先删除磁盘日志再清除内存标记并返回错误，导入完成日志删除失败时保留日志与内存记录以便重试，重试成功后不会重复应用已完成阶段。 | [`c9a3ed1b`](https://github.com/muutot/FlowDesk/commit/c9a3ed1b) [`31a492e7`](https://github.com/muutot/FlowDesk/commit/31a492e7)
- **SQLite 旧版日统计表迁移** — 同时含 `data` 列与宽列的 hybrid 表迁移改为事务内重建宽表，解析并按较大值合并 `data` JSON 计数后保留 `<table>_legacy_backup` 备份表，不再直接 `DROP COLUMN` 丢失 JSON 计数。 | [`a8629bdc`](https://github.com/muutot/FlowDesk/commit/a8629bdc)
- **MongoDB 合并导入、备份镜像与安全模式一致性** — 远端部分日期已写入后失败会保留导入日志中的待确认阶段并拒绝同签名自动 Merge（要求显式覆盖），本地校验失败仍可按 Merge 重试；SQLite 主库 + MongoDB 备份下，导入前备份存在未同步脏日期时改为读取主库最终全天状态并以幂等整日快照写入，失败时保留待重连补偿；安全模式（E2E）下 MongoDB 主库镜像到本地 fallback 只读取当前 `device_id` 的按日快照，避免离线重启后再次快照双计（报表/导出仍使用跨设备聚合）。 | [`cc78bfdc`](https://github.com/muutot/FlowDesk/commit/cc78bfdc) [`6823ee4c`](https://github.com/muutot/FlowDesk/commit/6823ee4c) [`422e0634`](https://github.com/muutot/FlowDesk/commit/422e0634)
- **离线写入队列与本地读取失败处理** — `sync_journal.json` 持久化失败时不再确认该批数据，保留内存队列与回退数据等待重试；重放已应用但缩短队列持久化失败时不再把已应用操作插回队首；主库恢复后新的直接写入先尝试排空待重放队列。SQLite 主库重连时本地读取失败只把待同步日期放回队列并保持降级状态，不再误记为远端备份故障或触发熔断。 | [`bd83f3e5`](https://github.com/muutot/FlowDesk/commit/bd83f3e5) [`172e507e`](https://github.com/muutot/FlowDesk/commit/172e507e)
- **MongoDB 连接 URI 编码** — `build_uri` 对 `replicaSet`/`authSource`/`appName` 进行百分号编码并结构化追加一次超时参数；URI 解析失败时不再安装指向 `127.0.0.1:1` 的假客户端，`ensure_ready`/`try_ping` 返回明确的配置解析错误。 | [`ecae7360`](https://github.com/muutot/FlowDesk/commit/ecae7360)
- **兼容 API 降级回退标记** — MongoDB 主库不可用、兼容 API 读请求回退本地 fallback 数据时，`/history`、`/api/daily-totals`、`/api/daily-summary`、`/api/daily-app-stats` 携带 `X-FlowDesk-Degraded: true` 响应头，`/keycounts` 在加载 fallback 日基础统计时同样标记，`/events` 在对应计数前发送 `event: degraded` 事件。 | [`b723284e`](https://github.com/muutot/FlowDesk/commit/b723284e)
- **导出断连取消与资源释放** — 导出处理器在客户端断连（future 被丢弃）时通过 RAII 完成守卫取消导出并发布终态哨兵，进度 SSE 正常终止并释放数据库锁；导出循环在行/文档边界检查取消并尽快返回，会话条目使用唯一令牌与创建时间避免旧导出完成影响复用同一 session 的新会话。 | [`296b9e1b`](https://github.com/muutot/FlowDesk/commit/296b9e1b)
- **启动备份同步批量化与水位** — `sync_on_start` 首次备份同步改为一次批量行读取与后端批量/并发快照写入（安全模式先统一加密再以有界 32 并发分三段写入，SQLite 本地行读取改为 4 次范围查询），并新增按日内容指纹水位 `backup_sync_watermark.json`，主库与目标未变化时二次启动跳过远端写入，只重推新增或变化的日期。 | [`2a817500`](https://github.com/muutot/FlowDesk/commit/2a817500)
- **导入接口只解析一次请求体** — HTTP 导入接口只解析一次 JSON 为 `Value`，通过新的 `Runtime::import_value` 传入已解析值与原始文本，保留 100MB 限制、未知 schema 500 映射以及覆盖/合并语义。 | [`e573eea4`](https://github.com/muutot/FlowDesk/commit/e573eea4)

## 性能与内存

- **报告缓存按变更日刷新** — 持久化缓存不再按全局版本整体失效：保存只刷新实际写入日期的统计/应用/峰值并从每日原始活动缓存重建范围汇总，上一周期与未变日期缓存保持有效；`ActivityStore` 按本地日期缓存原始分钟汇总并精确失效。 | [`cd3be232`](https://github.com/muutot/FlowDesk/commit/cd3be232)
- **长范围报告缓存与上一周期响应** — 超过一年的长范围报告缓存只保留聚合标量与实时叠加日期所需的每日映射，清理活动日明细，内存不再随历史天数线性增长；报告响应共享 `Arc` 当前/上一周期数据，上一周期缓存命中时不再深拷贝整棵 JSON。 | [`fe0be239`](https://github.com/muutot/FlowDesk/commit/fe0be239) [`332ae1b1`](https://github.com/muutot/FlowDesk/commit/332ae1b1)
- **实时报告有效起点缓存与网络实时叠加** — 按日期范围、持久化版本与连接健康状态缓存持久化有效起始日期和活动最早日期，实时输入仅扫描内存中的非零日期而不再克隆整日计数/活动映射；网络流量页历史序列与明细只随报告/时段缓存，今日实时值通过纯叠加函数只替换当日行或图表点，未变化时复用原数组与对象，采样器推送的速度/总量/状态均未变化时不通知订阅者。 | [`1c135aad`](https://github.com/muutot/FlowDesk/commit/1c135aad) [`f9832b8a`](https://github.com/muutot/FlowDesk/commit/f9832b8a)
- **待办热路径优化** — 待办工作台统计、树、根统计与到期分桶按 items 与分钟桶记忆化，拖动开始时一次缓存行矩形并在 pointermove 中用 `requestAnimationFrame` 合并（释放前刷新最后一次移动），`TodoPage` 用 `useCallback` 稳定 `onReorder`；提醒调度每次唤醒只解析一次截止时间与会议重复系列，已触发集合查询不再分配字符串键；子树查询与计划列表改用索引解析并只克隆必要行。 | [`bfad5123`](https://github.com/muutot/FlowDesk/commit/bfad5123) [`80141e8a`](https://github.com/muutot/FlowDesk/commit/80141e8a) [`5db9358f`](https://github.com/muutot/FlowDesk/commit/5db9358f)

## 界面与无障碍

- **日期与时间弹层焦点与定位** — 日历与时间弹层作为独立焦点域捕获 Tab/Shift+Tab，关闭或选择日期后焦点回到触发按钮，切换年份/月份面板时把焦点迁移到新面板的选中或首个可用按钮；窗口缩放时改用当前打开侧（日期或时间）的触发按钮定位。 | [`e7e18f77`](https://github.com/muutot/FlowDesk/commit/e7e18f77)
- **应用图标解析取消后仍写入共享状态** — 移除 `ingestAppIcons` 的取消门控，仍在途去重期间由旧请求解析到的图标会直接合并进全局图标状态，避免切换时段或刷新竞态后占位图标一直空缺。 | [`07aaa6d2`](https://github.com/muutot/FlowDesk/commit/07aaa6d2)

## 构建与工程

- **构建、样式与冒烟脚本加固** — 移除已漂移的 `pnpm-lock.yaml`，前端统一以 `package-lock.json` / npm 为唯一包管理器；新增 Tauri 前端包与 Rust crate 主次版本一致性校验脚本并接入 `npm run check` 与 CI；修复 `frontend/styles.css` 无效 CSS 值、清理 17 个死选择器并新增基于 css-tree 的 `scripts/check-css.mjs` 校验；修复预发布版本构建将带后缀版本号写入 Windows 资源并改写受版本跟踪的 `static/icon/app.rc` 的问题（改为通过共享转换在 `OUT_DIR` 生成资源，不再修改仓库文件）；桌面冒烟脚本 `--smoke-test` 在吐司通知注册表备份失败时于启动子进程前中止，并检查恢复阶段退出状态、仅导入成功且无失败时删除备份。 | [`6f744e8a`](https://github.com/muutot/FlowDesk/commit/6f744e8a) [`354b1e89`](https://github.com/muutot/FlowDesk/commit/354b1e89) [`d008ee6a`](https://github.com/muutot/FlowDesk/commit/d008ee6a) [`6a96c689`](https://github.com/muutot/FlowDesk/commit/6a96c689) [`21c33ff2`](https://github.com/muutot/FlowDesk/commit/21c33ff2)

---

## 构建产物

- **主程序**: `flowdesk-desktop.exe`
- **NSIS 安装包**: `FlowDesk_4.1.0_x64-setup.exe`
- **校验和**: `sha256sums.txt`
