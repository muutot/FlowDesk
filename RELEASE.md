# FlowDesk v3.8.0

> 新增每日网络流量统计、待办清单直接拖动排序、分层父项选择器与默认统计时段，完善待办详情子项显示，并完成一轮运行期安全、数据库同步与桌面端稳定性加固。
>
> Released: 2026-12-29

---

## 网络流量

- **新增每日网络流量统计** — 提供「网络流量」页面、总览卡片与悬浮总览实时网速：托盘后台每 5 秒采样网卡计数、窗口可见时每秒刷新速率，按本地日期把每日上下行总量存入 `network.sqlite`；支持自动、全部或指定网卡，提供区间趋势图、今日/本月/累计统计、数据表与 `/api/network`。仅统计网卡总字节数，不记录网址、域名、IP、MAC 或数据包内容，可在 `config.json` 的 `network.enabled` 关闭；备份导入导出包含可选 `network` 字段，旧备份导入后保留现有流量。 | [`e20d6245`](https://github.com/muutot/FlowDesk/commit/e20d6245)

## 待办与提醒

- **清单页直接拖动排序** — 移除行首拖动手柄，改为从条目行空白或标题区域直接拖动：智能排序下拖到同级条目的上/下边缘显示插入线并调整顶层或同父项下的子项顺序（隐藏的已完成/已归档子项一并计入完整顺序保存），拖到另一条待办中间仍设为子项、拖到顶部「拖到此处设为顶层」区域仍移回顶层，其他排序下不触发排序；新增 `reorder_todo_roots` IPC 与 `TodoStore::reorder_roots` 持久保存未完成顶层顺序，浏览器演示模式与后端排序一致，拖动期间禁止选中文本并通过读屏状态区播报排序结果。 | [`7c182c53`](https://github.com/muutot/FlowDesk/commit/7c182c53)
- **详情「子项」页签显示已完成条目** — 「子项」页签按需加载并列出已完成与已归档的直接子项，进度按全部直接子项统计，清单中仍只显示未完成子项；已完成或已归档的子项与父项不能再添加下级子项，拖动排序仅在摘要确认子项完整（包含已完成的同级子项）时可用，完成根待办时详情保持挂载不丢失页签与草稿。 | [`523250f2`](https://github.com/muutot/FlowDesk/commit/523250f2)
- **分层父项选择器与无障碍** — 详情页「父项」选择器改为按层级逐级展开的多级列表，默认只显示顶层，打开时仅展开当前父项所在路径，搜索可直达任意层级并保留祖先路径，满员父项作为不可选分组仍可展开选择其子项；补充 ARIA 树语义、方向键与左右键导航、Tab 焦点圈闭及不可选原因提示，空白搜索或输入法组合中的回车不再误选「无（顶层）」。 | [`89967cec`](https://github.com/muutot/FlowDesk/commit/89967cec) [`7225ee6d`](https://github.com/muutot/FlowDesk/commit/7225ee6d)
- **父项上限与下拉选择框修复** — 候选与校验改用待办摘要全量计数，已完成/已归档子项同样计入满员父项，顶层达到 500 条时详情选择器与拖动均不允许移回顶层，并拒绝循环父项链接；同时修复下拉选择框（含父项选择器）按下时整体缩小的问题。 | [`0eb44f74`](https://github.com/muutot/FlowDesk/commit/0eb44f74) [`55d2dba4`](https://github.com/muutot/FlowDesk/commit/55d2dba4)
- **待办详情与清单稳定性** — 详情在刷新、筛选及已完成/归档视图切换后保持一致，上一条/下一条不再越界跳转，按需加载失败可重试；写入失败保留输入与草稿，进展编辑按条目 ID 关联，日期/时长/清空时间校验与后端一致，会议关联先剔除失效待办再计入 50 条上限；弹窗补齐 Tab 焦点圈闭与 Escape 分层，下拉/日期弹层打开时不被详情快捷键抢占，日期时间分段可编辑、分类 chip 支持键盘操作；清单派生数据 memo 化、会议重载与待办写入解耦，跨午夜刷新「我的今天」，常驻显示只读与隔离健康警告，托盘模式补发保存失败提示。 | [`7a53a2b5`](https://github.com/muutot/FlowDesk/commit/7a53a2b5)
- **待办树与排序边界修复** — 修复完成子项时排序比较违反全序导致 Rust 排序 panic 并中止应用的问题，改为显式构建顶层与兄弟组顺序；父项被清空或归档时子项提升到顶层，500 条顶层上限只统计活跃行并在报错中说明，已完成/已归档父项拒绝新子项，只读待办库在备份损坏文件后可从导入快照恢复，树遍历改用 `TodoIndex` 索引。 | [`acc67689`](https://github.com/muutot/FlowDesk/commit/acc67689) [`ebccf9ab`](https://github.com/muutot/FlowDesk/commit/ebccf9ab)
- **提醒支持夏令时与秒级提前量** — 提醒时间按本地墙钟处理夏令时（回拨取较早时刻、跳过取推后时刻），保留秒级提前量使提醒与到点文案区分，`next_wake` 基于本轮时钟避免跨秒漏提醒。 | [`42efb0a3`](https://github.com/muutot/FlowDesk/commit/42efb0a3)

## 界面与设置

- **默认统计时段** — 偏好设置 → 外观新增「默认统计时段」，可选今天 / 本周 / 本月 / 近 7 天 / 近 30 天，切换后立即应用到当前工作台并记入本机 localStorage（`flowdesk-default-range`），写入失败不影响本次切换；未设置时默认近 7 天，自定义区间不保存为默认，悬浮总览仍默认显示今天，加载占位时段跟随所选预设。 | [`95b4739c`](https://github.com/muutot/FlowDesk/commit/95b4739c)
- **侧边栏精简** — 移除侧边栏顶部「个人工作台」卡片（含「工作空间」小标题）与底部「只记录频次」隐私说明卡，保留品牌标识、主导航、偏好设置入口与版本号，并清理不再使用的 `.workspace`、`.nav-caption`、`.privacy-mini` 样式。 | [`2280b49b`](https://github.com/muutot/FlowDesk/commit/2280b49b)
- **应用归类新增「添加到其它」** — 「待归类」页签每个应用行在「归类到…」下拉旁新增独立「添加到其它」按钮，一键归入内置「其它」（No Kind）分类并移出待归类；「归类到…」下拉不再重复列出「其它」，No Kind 页签每行新增取消归类按钮（移回待归类），双栏在 1080px 以下提前改为单栏；沿用 `assign_app_category` / `unassign_app` IPC，schema 不变。 | [`c104c9a1`](https://github.com/muutot/FlowDesk/commit/c104c9a1)
- **交互与表单校验修复** — 会议可见范围覆盖整月网格并处理夏令时空档，折叠已编辑日程前提示，禁用控件提示改用 `elementFromPoint` 命中并缓存，下拉框支持键盘导航与 ARIA 状态；日期时间草稿统一分段校验并拒绝非法输入，数值保存筛选条件归一化匹配，快速添加的优先级/时间解析要求词边界并强制日期时间配对，浏览器导入预览接受当前待办导出格式。 | [`d7aa8bc5`](https://github.com/muutot/FlowDesk/commit/d7aa8bc5) [`9082a30f`](https://github.com/muutot/FlowDesk/commit/9082a30f)
- **演示模式与工作台统计对齐** — 浏览器演示模式的应用分类新建/合并/取消归类改为只读，待办/会议契约对齐 Rust 后端（日期四位年夹取、修剪、级联删除、重复规则校验、本地时间戳、演示写入走校验）；工作台到期卡片与面板只统计顶层条目并共用 `dueState`，隐藏标签页保持加载状态并在退出演示后清除旧报表，键盘调节提前提醒同样持久化，前台锚点跟随今天、分类筛选跨时段重置。 | [`0aeefa74`](https://github.com/muutot/FlowDesk/commit/0aeefa74) [`08172729`](https://github.com/muutot/FlowDesk/commit/08172729)

## 运行期与存储

- **本地 API、导入与加密加固** — 本地 API 校验 Host/Origin/Sec-Fetch-Site 并支持可选 `api_token`，导入限制 100 MB 并校验日期范围；覆盖导入按日期整日替换分钟活动与日统计，累计计算防溢出并在数据库降级/恢复后刷新报表缓存；便携模式尽力收紧配置、数据库与日志目录为受保护 DACL；本地加密升级为每库随机盐 v4 PBKDF2（60 万次），迁移旧安全块并拒绝纯空白口令；新增有界崩溃/错误日志、待办/会议健康状态，托盘模式补发待保存错误并记录 toast 注册失败。 | [`c7f54dd5`](https://github.com/muutot/FlowDesk/commit/c7f54dd5)
- **MongoDB 同步与旧表迁移修复** — MongoDB 导出只给单侧日期时正确过滤；主库无 fallback 时保留待同步写入并以原子日志幂等重放；覆盖导入同步替换日摘要峰值，本地校验错误不再触发熔断，回退库镜像整日数据与归属，打开时创建摘要/应用索引，v3 安全块绑定 AAD 并拒绝迁移后的旧 v2 块；旧版 `(date,key,count)` 平面表在事务中迁移并保留备份重命名，合并导入传播宽表读取错误而不是吞掉。 | [`ad3a82f7`](https://github.com/muutot/FlowDesk/commit/ad3a82f7) [`e55ec22c`](https://github.com/muutot/FlowDesk/commit/e55ec22c)
- **导入日志、退出保存与缓存边界** — 导入先写阶段日志再落库并在完成后清除，前台备份行先校验再提交；加载所需日基数时不持数据写锁并暂停发布实时绝对计数，应用时长与分类同事务更新，归档缓存设上限并随界面释放清空，启动检查 `UsageStore` 可写并暴露前台错误；MongoDB 主库不可用而回退本地缓冲时拒绝输出不完整备份，`stop()` 首次落盘失败时保留保存循环与前台采样器继续运行，退出时收尾未保存计数与前台会话，相对日志路径解析到单一 `logs` 目录，同时修正前台空闲归属的实际输入时刻、暴露保存线程异常。 | [`a4ffcd26`](https://github.com/muutot/FlowDesk/commit/a4ffcd26) [`2661ada8`](https://github.com/muutot/FlowDesk/commit/2661ada8)

## 桌面端

- **桌面端启动、悬浮窗与冒烟检查** — 启动失败统一上报错误，主窗口在运行时启动后创建；悬浮窗按物理像素在 HiDPI、负坐标与显示器切换下停靠并记忆；待办/会议命令移到阻塞线程池；`--notify-test` 失败退出码改为 3，冒烟测试将 `tray_visible` 视为提示；磁盘缓存在读取前检查大小并清理失败临时文件，保存还原后的窗口矩形并原子写面板/提醒文件；托盘动作与提醒写入失败不再只打日志，应用图标查找增加有界负缓存，收紧 CSP 与能力描述。 | [`70d7e9c5`](https://github.com/muutot/FlowDesk/commit/70d7e9c5)

## 发布与工程

- **CI 与发布守卫加固** — CI 拆分构建与发布任务，仅发布任务授予 `contents: write` 并默认关闭检出凭据；增加 PR 检查、Dependabot、固定工具链与 `cargo --locked` 校验，`dumpbin` 输出缺失时失败并检测 EVEX AVX-512 编码，版本守卫覆盖 `Cargo.lock`、`package-lock`、README、DEVELOPMENT 与 `static/icon/app.rc`，构建脚本报告图标与资源写入失败。 | [`85bdac85`](https://github.com/muutot/FlowDesk/commit/85bdac85)
- **内置 SQLite 的 AVX-512 修复** — 修复 MSVC 19.44 的 `/O2` 自动向量化为内置 SQLite 生成 AVX-512VL（`vpmullq`）指令的问题：通过 `.cargo/config.toml` 为 C 编译启用 `/Os`，发布产物经 `dumpbin` 与守卫确认无 AVX-512；同时修正 AVX-512 守卫对 `62` 行的误判，避免把折行立即数或内嵌数据当作 EVEX。 | [`597d9ae6`](https://github.com/muutot/FlowDesk/commit/597d9ae6)
- **版本同步与文档对账** — 版本与清单文件同步升级至 `3.8.0`；README/DEVELOPMENT 对齐运行期行为（日志枚举与 `logs` 目录、`update_mode`、`rawinput` 采集、API 校验与可选 `api_token`、覆盖导入按日期整日替换、`db/crash.log` 位置与 256 KiB 上限、`--notify-test` 退出码 3、待办 schema v9 等），新增 `scripts/docs-consistency.test.mjs` 校验文档枚举、schema 与安全说明。 | [`044cd92c`](https://github.com/muutot/FlowDesk/commit/044cd92c) [`375f32ef`](https://github.com/muutot/FlowDesk/commit/375f32ef)
- **开发与诊断工具加固** — 按键与扫描码映射在工具间共享并补齐缺失键；Raw Input 隐藏窗口校验窗口过程与类名并在失败时清理，释放 `WM_INPUT` 缓冲；`db_check` 只读打开 SQLite 并解析 Mongo URI，`changelog_fmt` 对齐宽度检查与 CRLF 保留，隔离 `mouse_bench` 进程并移除过时构建脚本。 | [`1d1d58f4`](https://github.com/muutot/FlowDesk/commit/1d1d58f4)

---

## 构建产物

- **主程序**: `flowdesk-desktop.exe`
- **NSIS 安装包**: `FlowDesk_3.8.0_x64-setup.exe`
- **校验和**: `sha256sums.txt`
