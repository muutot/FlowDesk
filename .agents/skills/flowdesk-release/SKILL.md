---
name: flowdesk-release
description: Use when bumping the FlowDesk version, preparing or publishing a release, curating RELEASE.md, or changing the release scripts and workflows. Covers version anchors, the two-pass local release flow, RELEASE.md format, tag identity rules and recovery.
---

# FlowDesk Release Skill

本技能说明 FlowDesk 的发布流程。细节与回滚方案见 `docs/RELEASE.md`，版本锚点与日常约定见 `DEVELOPMENT.md` 第 3 节。发布脚本只在本机操作 Git，**从不 push**；推送由用户手动完成。

## 硬规则

1. **tag 只指向发布提交**。`vX.Y.Z` 必须指向主题为 `chore(release): bump version to X.Y.Z` 的提交，不能指向功能、修复、合并提交或其他任何提交。`scripts/release.mjs` 会拒绝给非发布提交打 tag；`scripts/validate-release-version.mjs` 在 CI Resolve 阶段再次校验。
2. **发布提交只包含发布文件**：`version`、`package.json`、`package-lock.json`、`Cargo.toml`、`Cargo.lock`、`src-tauri/Cargo.toml`、`src-tauri/tauri.conf.json`、`static/icon/app.rc`、`README.md`、`DEVELOPMENT.md`、`CHANGELOG.md`、`RELEASE.md`。代码修复、测试、脚本改动必须先单独提交，不能折进发布提交。`scripts/release.mjs` 在本地拦截，`validate-release-version.mjs` 在远端复核。
3. **`Cargo.lock` 只允许改根包的版本行**（`flowdesk` 与 `flowdesk-desktop` 的 `version`）。依赖锁文件更新必须单独提交并在提交前验证；发布提交里出现其他依赖变化会被校验拒绝。
4. **`RELEASE.md` 是 GitHub Release 正文的唯一来源**，手工按用户视角整理，不再直接截取 `CHANGELOG.md` 的原始条目。CI 读取 `RELEASE.md` 作为 release body，并校验标题、日期、构建产物文件名和提交链接。
5. **发布流程不本地打包**。本地只做版本 bump、校验、提交与打 tag；构建、AVX-512 守卫、冒烟测试与产物上传由推送 tag 后的 GitHub Actions 完成。

## 提交信息格式

普通提交使用 Conventional Commits，英文小写祈使句：`type(scope): summary`（scope 可省略，例如 `fix(ui): align floating network section`）。允许的 type：`feat`、`fix`、`docs`、`refactor`、`style`、`perf`、`test`、`chore`、`build`、`ci`、`revert`。发布提交固定为 `chore(release): bump version to X.Y.Z`。`.githooks/commit-msg`（`npm run hooks:install` 安装）和 CI 的 PR 检查会校验这一约定。

## 发布前检查（Pre-release gate）

在最终代码树上运行，确认全部通过后再开始发布：

```powershell
npm run check                  # tsc --noEmit + Vitest（含发布脚本测试）
cargo test --workspace --locked
```

如需格式化前端改动，先运行 `npm run format` 并单独提交格式化结果，再开始发布。

## 两阶段发布流程

先确认工作区没有本次发布之外的改动（`git status`）。`scripts/release.mjs` 只允许发布文件集合内有未提交改动；其他文件必须先提交，仅暂存未提交同样会被拒绝。

### Pass 1：bump 版本并检查 `RELEASE.md`

```powershell
node scripts/release.mjs 3.9.0          # 指定版本
node scripts/release.mjs patch          # 3.8.0 -> 3.8.1
node scripts/release.mjs minor          # 3.8.0 -> 3.9.0
node scripts/release.mjs major          # 3.8.0 -> 4.0.0
node scripts/release.mjs --dry-run 3.9.0  # 演练：仍会改版本文件，但不提交/打 tag
```

脚本依次：

1. 校验工作区只有发布文件改动，重写全部版本锚点（`version`、`package.json`、`package-lock.json`、两个 `Cargo.toml`、`Cargo.lock` 根包行、`src-tauri/tauri.conf.json`、`README.md`、`DEVELOPMENT.md`、`static/icon/app.rc`）。
2. 把 `CHANGELOG.md` 的 `## [Unreleased]` 标题改为 `## [X.Y.Z]`（没有 `[Unreleased]` 时中止并提示先整理未发布条目；当前版本已是目标版本时保留幂等）。
3. 校验版本锚点、`CHANGELOG.md` 的目标版本小节与 `RELEASE.md`。若 `RELEASE.md` 仍是旧版本，打印提示并以退出码 0 结束，**不提交也不打 tag**。

### Between passes：整理 `RELEASE.md`

根据 `CHANGELOG.md`、`node scripts/changelog.mjs --from v<旧版本> --to HEAD` 输出的提交摘要以及代码差异，按 `.agents/skills/flowdesk-release/release_template.md` 写 `RELEASE.md`：

- 第一行固定 `# FlowDesk vX.Y.Z`；引用块内包含一句概述与 `> Released: YYYY-MM-DD`（真实发布/整理日期）。
- 用中文 `##` 分组，条目格式为 `- **标题** — 说明 | [\`8位短哈希\`](https://github.com/muutot/FlowDesk/commit/8位短哈希)`；多个提交用空格分隔多个链接。
- 短哈希必须是 8 位小写十六进制，提交真实存在且是发布提交的祖先；不要编造哈希。
- 不要粘贴原始 changelog 行或旧仓库 `muutot/keymouse_monitor` 链接。
- 末尾保留 `---` 与 `## 构建产物`，依次列出 `flowdesk-desktop.exe`、`FlowDesk_X.Y.Z_x64-setup.exe`、`sha256sums.txt`，安装包文件名必须与版本一致。

`RELEASE.md` 不提交，Pass 2 会把它和版本文件一起放进发布提交。

### Pass 2：校验、提交并打 tag

再次运行同一条命令（版本已 bump，会跳过重复修改）：

```powershell
node scripts/release.mjs 3.9.0
```

脚本会重新校验（`RELEASE.md` 就绪后才继续）、只暂存发布文件、提交 `chore(release): bump version to 3.9.0`、创建 annotated tag `v3.9.0`。如果目标 tag 已存在但不指向当前发布提交，脚本会拒绝并提示手动处理。

### 推送（手动）

脚本不 push。确认无误后**先推分支、后推 tag**（tag 才会触发发布工作流）：

```powershell
git push origin refs/heads/main
git push origin refs/tags/v3.9.0
```

在短期发布分支上时使用 `git push origin refs/heads/<branch>`，最后合并回 `main`。

## CI 发布流程

推送 `vX.Y.Z` tag（或在 Actions 手动触发并输入版本）后，`.github/workflows/release.yml` 执行：

1. `resolve`：`node scripts/validate-release-version.mjs --resolve` 解析 tag 提交，校验 tag 身份、版本锚点、`Cargo.lock` 根包版本、发布提交文件白名单、非合并提交，以及 `RELEASE.md` 的提交链接，输出 `release_tag`、`release_sha`、`version`、`prerelease`。
2. `verify-frontend`、`verify-rust` 与 `build` 并行：前两者校验前端（`npm run check`）与 Rust（`cargo test --workspace --locked`）；`build` 检出同一个 `release_sha`，构建 Tauri 程序与 NSIS 安装包，运行 AVX-512 守卫、原生 IPC 冒烟测试并生成 `sha256sums.txt`。
3. `release`：下载构建产物，核对安装包文件名与版本一致后创建 **draft** release 并上传 `RELEASE.md` 正文与全部产物。
4. `publish`：仅当 `resolve`、两个 verify 与 `build`、`release` 全部成功后，使用 `gh release edit --draft=false` 发布；正式版本带 `--latest`，预发布版本不加 `--latest`。

构建或校验失败时保持 draft，不自动发布。

## 发布后的失败处理与回滚

- **tag 尚未推送**：`git tag -d vX.Y.Z`，修正问题（必要时 `git reset --hard HEAD~1` 或 `git reset --soft HEAD~1` 后重新运行脚本）。
- **tag 已推送但 CI 失败、尚未发布**：删除远端 tag（`git push origin :refs/tags/vX.Y.Z`）与对应 draft release，修复问题并单独提交，然后重新运行两阶段流程生成新的发布提交与 tag。
- **Release 已发布**：不要重写已发布历史或强推 tag。需要修复时直接开发并在下一个 patch 版本发布；若必须撤回，先在 GitHub 删除该 Release 与远端 tag，再发布修复版本。
- 不要使用 `git rebase`/`git push --force` 删除旧发布提交；FlowDesk 历史中存在多轮重写遗留的备份引用，重写会破坏提交链接和发布延续性。
