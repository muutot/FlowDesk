---
name: flowdesk-readonly-insights
description: 通过 FlowDesk 流迹的本地只读 stdio MCP 工具查看当日简报、区间对比、时间线聚合、周回顾上下文与数据缺口；不修改任何本机数据。
---

# FlowDesk 流迹只读洞察

本 Skill 面向 `flowdesk-desktop --mcp-stdio` 提供的本地只读 MCP 入口。FlowDesk 的采集与统计都发生在 Windows 本机，本入口只读取数据目录中的统计快照与经过校验的 JSON 文档；它不监听端口、不创建 WebView、不常驻轮询、不访问网络，也不提供任何写入、改期、删除或自动排程工具。

## 隐私与边界

FlowDesk 自身不联网，但 MCP 客户端可能把工具结果发给模型提供方。

- 只调用下方列出的五个只读工具（全部带 `readOnlyHint: true`）；不要尝试写入、修改、改期、删除或自动安排待办/会议。
- 工具不返回原始数据库、逐键明细、窗口标题、数据目录路径、token、配置、网卡硬件信息或待办/会议文字内容。
- 被忽略应用（`privacy-settings.json`）的记录已从统计和所有工具输出中排除；忽略列表损坏时工具会失败关闭，而不是当作空列表继续。
- 当结果含 `no_data`、`status: "partial"`、`unknown_seconds` 或数值为 `null` 时，必须如实说明缺失/未知，**不得把 `0` 或空数组当成结论**。数据陈旧时先报告 `get_data_inventory` 的 `stale` / `stale_days`。
- `get_todo_review_context` 默认且当前不返回待办标题、备注、标签或进展内容；不要从计数反推或要求模型猜测具体待办。
- 不要要求自由 SQL/AQL；聚合口径全部来自 FlowDesk 现有 Rust 报表/查询逻辑。`get_range_summary` 单次最多 92 天，`top_n` 为 1–20，单个工具结果上限 64 KiB（超出返回 `response_too_large`）。

## 只读工具

| 工具 | 参数 | 返回字段 |
| --- | --- | --- |
| `get_day_summary` | `date`（YYYY-MM-DD）、可选 `top_n`（1–20，默认 5） | `date`、`status`、`no_data`、`unknown_seconds`；`input`（`keys`/`clicks`/`scrolls`/`active_seconds`/`unknown_seconds`）；`foreground`（`seconds`、Top N `apps` 含 `app`/`category`/`category_name`/`seconds`、`categories`、`app_total_count`/`apps_truncated`）；`network`（`up_bytes`/`down_bytes`）；`todos`（`planned_count`/`completed_count`）；`meetings`（`count`） |
| `get_range_summary` | `start`、`end`（YYYY-MM-DD，含两端，最多 92 天）、可选 `top_n`（默认 5） | 区间合计 `input`/`foreground`/`network`；`coverage`（各采集口径覆盖天数、缺失日期与 `unknown_seconds`）；`comparison`（与上一等长周期对比：`available`、`reason`、`previous_*`、各增量；不可比时增量与不可用数值为 `null`） |
| `get_timeline_summary` | `date`、可选 `top_n`（1–20，默认 10） | `granularity`（`segments` 或 `hourly`）、`aggregate_only`、24 个 `hours`（`foreground_seconds`/`input_active_seconds`/`keys`/`clicks`/`scrolls`）、应用与分类聚合、`input`/`foreground`；明确 `window_titles_included: false` |
| `get_todo_review_context` | 可选 `date`（默认今天） | `week_start`/`week_end`、`todos`（完成/活跃/归档/逾期/收件箱/未动/下周重点/计划计数）、`load`（`actual_available`、`sessions_status`、`total_minutes`、`task_count`、按日 `minutes`/`count`/`actual_minutes`/`estimate_minutes`）；`titles_included: false`、`notes_included: false` |
| `get_data_inventory` | 无 | 可用日期范围、各模块日期范围与条数、SQLite/JSON schema 版本、`stale`/`stale_days`/`latest_data_date`、缺口 `missing_dates` 与 `aggregate_only_dates`、暂停/忽略/归档原因说明、隐私标记与 `privacy_note` |

## 客户端配置

随包提供客户端配置示例 `config.example.json`。启动命令为：

```text
flowdesk-desktop.exe --mcp-stdio [--data-dir <FlowDesk 数据目录>]
```

省略 `--data-dir` 时读取 exe 同级的便携数据目录（`db/*.sqlite` 与 `*.json`）。把配置中的可执行文件路径替换为本机实际路径即可；不同 MCP 客户端字段名可能不同，按客户端要求调整。stdio 进程在 stdin 关闭（EOF）时自行退出。

## 提示词模板

### 今日简报

> 请先调用 `get_data_inventory` 确认今天的数据是否可用/是否陈旧，再调用 `get_day_summary(date=今天)`。用中文给出今日输入总量、输入活跃、前台 Top 应用与分类、网络上下行、计划/完成待办数与会议数。若 `status` 为 `no_data`/`partial`，或存在 `unknown_seconds`、`null` 字段，必须明确说明缺失范围；不要输出未被工具提供的待办标题或猜测内容。

### 本周回顾

> 请调用 `get_todo_review_context(date=今天)`，总结本周完成、逾期、计划、收件箱、未动与下周重点的待办计数，以及本周负荷的已确认实际/预估分钟数与 `actual_available` 状态。仅基于返回的统计数字，不请求、不编造待办标题或备注；如果会话/待办数据缺失（`partial`/`no_data`/`null`），请说明哪些部分不可得。

### 对比上周

> 请先调用 `get_data_inventory` 查看可用日期与缺口，再调用 `get_range_summary`：本周至今用 `start=本周一, end=今天`（上一等长周期由工具对比）；如果要比较完整上周，用 `start=上周一, end=上周日`。输出输入、前台、网络的当前值与上一周期及增量，并明确列出 `comparison.available=false` 的原因（`no_data`/`partial_coverage`/`no_previous_period`）。不得在覆盖不完整或基期为 0 时伪造百分比或把缺失当 0；需要小时分布时再调用 `get_timeline_summary`。
