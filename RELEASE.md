# FlowDesk v4.0.0

> 新增会议开始桌面提醒与按会议系列设置提醒提前时间、「我的今天」改为随待办保存计划日期、TrafficMonitor 历史流量导入导出，以及不限长度的统计时段；同时将 Rust 工作区按领域拆分为独立 crate、完成前后端大模块拆分，并启用两阶段本地发布流程与整理后的 Release 正文。
>
> Released: 2026-12-29

---

## 会议与提醒

- **会议开始桌面提醒** — 与待办共用全局提醒开关和提前分钟数（5–120 分钟），在每次会议开始前和开始时各通知一次，通知包含会议时间范围与当天地点；每天/每周/每月及带结束日期的周期会议按日历规则逐次提醒，修改会议会立即唤醒调度，关闭提醒时不读取会议列表，重启或重新开启后不补发已错过的会议时刻。 | [`765ea15e`](https://github.com/muutot/FlowDesk/commit/765ea15e)
- **会议系列单独设置提醒提前时间** — 编辑弹窗「基本信息」可用秒/分钟/小时/天填写（留空跟随全局，0 秒表示仅在开始时提醒，最多 1 天），作用于该系列每次发生；调度在提前时刻与开始时按会议级覆盖提醒，`meetings.json` schema 升至 v4（新增可选 `reminder_lead_seconds`，读取 v3 保留原有日程内容并默认跟随全局，写入时升级）。 | [`78fe9db3`](https://github.com/muutot/FlowDesk/commit/78fe9db3)

## 待办与日历

- **「我的今天」改为随条目保存计划日期** — 「加入今天」「移出今天」「保存并加入我的今天」直接设置或清除条目的 `planned_date`，不再把成员列表放在 localStorage；待办 schema 升级到 v10（`todos.json`、导入/导出与演示数据同步，旧 v1–v9 文件读取为未计划，下一次写入落盘为 v10），截止日期保持不变，完成与归档保留计划日期，重复任务生成的下一实例不带计划日期；新增 `list_planned_todos` 命令按需读取有计划的未归档条目（含已完成），本地只保存当天的重点与手动顺序（v3），旧版 v1/v2 本地选择在首次加载后一次性写回条目的计划日期（失败时保留旧数据以便重试）。 | [`26ccf65a`](https://github.com/muutot/FlowDesk/commit/26ccf65a)
- **待办工作台与日历按计划日期展示** — 工作台「我的今天」保留已完成的计划条目并显示删除线与勾选标记（不再计入预估时长、不能设为重点或拖动排序，仍可移出），未完成的昨日计划进入「昨日待整理」；日历今天格子按手动顺序显示今天的计划条目（含子项与已完成），过去日期按计划日期显示只读的「当日计划」（淡紫色虚线，已完成条目显示删除线且不可拖动，已按截止/创建日期落在那天的条目仍可拖动），未来计划日期不显示；图例、悬浮提示与读屏标签同步更新。 | [`26ccf65a`](https://github.com/muutot/FlowDesk/commit/26ccf65a) [`72bb1d27`](https://github.com/muutot/FlowDesk/commit/72bb1d27)

## 网络流量

- **TrafficMonitor 历史流量导入与导出** — 偏好设置「数据备份」新增网络流量导入与导出（网络流量页「每日明细」不再放导入按钮）：导入 TrafficMonitor 的 `history_traffic.dat` 前先预览天数、日期范围与上下行合计，确认后才写入；按 `YYYY/MM/DD 上传/下载` 行解析并以 KB（1024 字节）换算，旧版单值行按下载计、同一天多行相加、无法解析/全零/晚于今天的行忽略；只替换文件中出现日期的 FlowDesk 每日流量，其余日期保持不变，导入前暂停采集并落盘，写入后重载今日累计并重建基线。导出可选 TrafficMonitor 兼容的 `history_traffic.dat`（`lines: "N"` 头、按日期倒序、字节按 KB 向下取整并省略不足 1 KB 的日期）或精确字节数的 CSV（`date,up_bytes,down_bytes`），均包含尚未落盘的今日数据；新增 `preview_traffic_monitor_import`、`import_traffic_monitor_history` 与 `export_network_traffic` IPC 命令。 | [`6335c5e2`](https://github.com/muutot/FlowDesk/commit/6335c5e2) [`66a47015`](https://github.com/muutot/FlowDesk/commit/66a47015)
- **悬浮总览网络流量跟随所选时段** — 悬浮总览网络流量区块与其他分区对齐：去掉残留的卡片内边距并补齐顶部分隔线；下载、上传与合计改为跟随顶部今天/本周/本月/近 7 天/近 30 天时段显示所选区间流量，当日尚未落库时实时流量也计入区间合计。 | [`e1bc0032`](https://github.com/muutot/FlowDesk/commit/e1bc0032)

## 统计与分析

- **统计时段不再限制 366 天** — 自定义日期范围可查询任意长度（仍校验合法 YYYY-MM-DD 日期、开始不晚于结束；界面另限制结束不晚于今天），键鼠报表、前台时长、网络流量与本地 API 都接受长区间。实际生效起点取所选开始日与查询范围内最早有数据日期中较晚者（范围内无数据时保持所选开始日），键鼠报表与网络流量报表都自动收缩到有数据的部分；生效时段在 366 天及以内时继续与前一等长时段比较；超过一年（367 天及以上）不再计算前一时段，也不再生成任何每日序列（不补齐空白日期、不逐日返回），只返回汇总数据与键位次数，CSV 导出跳过每日部分。总览、趋势分析与悬浮总览改为提示不显示趋势图，网络流量页隐藏每日流量趋势图与每日明细并提示仅显示汇总数据（所选时段合计仍按生效范围计算）；演示数据同样按数据窗口收缩并支持长区间，移除网络流量补日与演示数据的固定天数截断上限。 | [`97d09dbf`](https://github.com/muutot/FlowDesk/commit/97d09dbf) [`9cdacc88`](https://github.com/muutot/FlowDesk/commit/9cdacc88)

## 界面

- **下拉选择框长选项不再被裁切** — 修复下拉选择框（含网络流量页「切换网卡」）长选项撑宽菜单网格后被横向滚动裁切的问题：菜单与列表改用 `minmax(0, 1fr)` 轨道，选项文字移入可省略的 `.app-sort-label`；网卡下拉菜单最小宽度提高到 320px 并按窗口宽度夹取，首行选项与搜索框不再被裁掉。 | [`6335c5e2`](https://github.com/muutot/FlowDesk/commit/6335c5e2)

## 架构与重构

- **Rust 工作区按领域拆分为独立 crate** — `flowdesk-log`（日志宏、轮转、panic 钩子与 `LogConfig`）、`flowdesk-db`（SQLite/MongoDB 后端、同步日志与写入探测）、`flowdesk-todo`（待办/会议/提醒）、`flowdesk-activity`（活动模型、分钟分析与归档）、`flowdesk-capture`（键鼠监听、前台时长、分类与网络采样）；根 `flowdesk` 仅保留 `runtime`/`api`/`config`/`security` 并以原有 `flowdesk::*` 路径重导出各领域模块，新增 `test-support` 特性承载跨 crate 测试钩子，`npm run test:rust` 改为 `cargo test --workspace`。 | [`1e026b7f`](https://github.com/muutot/FlowDesk/commit/1e026b7f)
- **Rust 与前端大文件按职责拆分** — `flowdesk-todo` 的 `todo/`、`meeting/`、`todo_reminder/`，`flowdesk-db` 的 `orchestrator/`、`sqlite/`、`mongodb/`，`flowdesk-activity` 的 `analytics/`、`data/`、`activity_archive/`，`flowdesk-capture` 的 `foreground_time/`、`network_monitor/`，`flowdesk-log` 的轮转/初始化/panic 模块，根 crate 的 `runtime/`、`api/`，以及 `src-tauri/src/` 的 `app.rs`、`commands/`、`tray.rs`、`windows.rs` 等；前端 `components.tsx` 变为统一出口，实现移入 `frontend/components/`；公开路径、命令名与行为保持不变，README/DEVELOPMENT 同步结构说明。 | [`78985528`](https://github.com/muutot/FlowDesk/commit/78985528) [`e28ddebc`](https://github.com/muutot/FlowDesk/commit/e28ddebc)
- **前端组合根与领域模块拆分** — `service.ts`、`todos.ts`、`meetings.ts` 变为统一重导出出口，实现按领域移入 `frontend/service/`、`frontend/todos/` 与 `frontend/meetings/`；`App.tsx`、`TodoPage.tsx`、`TodoDetail.tsx`、`TodoMeetings.tsx` 收敛为组合根/编排器，大量页面区块、弹窗与状态逻辑移入同目录组件和 `use*` hook；导出名、状态归属与交互行为保持不变，源码断言测试同步更新。 | [`c21b5c78`](https://github.com/muutot/FlowDesk/commit/c21b5c78) [`7b72254c`](https://github.com/muutot/FlowDesk/commit/7b72254c) [`d301af4a`](https://github.com/muutot/FlowDesk/commit/d301af4a) [`6ebcc95a`](https://github.com/muutot/FlowDesk/commit/6ebcc95a) [`9f356276`](https://github.com/muutot/FlowDesk/commit/9f356276) [`b00c95de`](https://github.com/muutot/FlowDesk/commit/b00c95de) [`e06a93be`](https://github.com/muutot/FlowDesk/commit/e06a93be)

## 发布与工程

- **两阶段本地发布流程与 Release 正文校验** — 新增 `scripts/release.mjs`（Pass 1 同步 11 个版本/清单/文档文件并把 `CHANGELOG.md` 的 `## [Unreleased]` 改为目标版本，`RELEASE.md` 未整理时停下等待整理；Pass 2 只暂存 12 个发布文件、提交 `chore(release): bump version to X.Y.Z` 并创建 annotated tag `vX.Y.Z`，不 push、不本地打包）与 `scripts/validate-release-version.mjs`（CI resolve 阶段复核 tag 身份、发布提交主题/文件白名单/非合并提交、`Cargo.lock` 仅根包版本变化与 `RELEASE.md` 提交链接）；`RELEASE.md` 成为 GitHub Release 正文唯一来源，CI 先建 draft，全部校验、测试与构建成功后由独立 publish 任务公开（正式版带 `--latest`，预发布不带）；新增校验 Conventional Commits 的本地 Git hooks 与 PR 检查、`.nvmrc`/`rust-toolchain.toml` 工具链固定、只读提交摘要 `scripts/changelog.mjs` 以及 `docs/RELEASE.md`、发布技能与模板。 | [`ee7a9116`](https://github.com/muutot/FlowDesk/commit/ee7a9116)

---

## 构建产物

- **主程序**: `flowdesk-desktop.exe`
- **NSIS 安装包**: `FlowDesk_4.0.0_x64-setup.exe`
- **校验和**: `sha256sums.txt`
