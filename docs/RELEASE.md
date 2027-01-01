# FlowDesk 发布流程

本文记录 FlowDesk 当前实际使用的发布流程、校验规则与失败恢复步骤。日常开发约定见 `DEVELOPMENT.md`，发布技能速查见 `.agents/skills/flowdesk-release/SKILL.md`，模板见 `.agents/skills/flowdesk-release/release_template.md`。与 `AGENTS.md` 的硬约束冲突时以 `AGENTS.md` 为准。

## 1. 原则

- **本地只准备版本提交与 tag**：`scripts/release.mjs` 只改版本文件、校验、提交并打 annotated tag，**从不 push、不打包**。构建、AVX-512 守卫、冒烟测试和上传产物全部交给推送 tag 后的 GitHub Actions。
- **tag 只指向发布提交**：`vX.Y.Z` 必须指向主题为 `chore(release): bump version to X.Y.Z` 的非合并提交，且该提交只包含发布文件集合。
- **`RELEASE.md` 是 Release 正文的唯一来源**：面向用户手工整理，不再直接截取 `CHANGELOG.md` 原文。
- **先 draft 后发布**：CI 先创建 draft Release 并上传全部产物，所有校验、测试与构建成功后才由独立 `publish` 任务公开。
- **不重写已发布历史**：不使用 `rebase`/强推 tag 删除已发布提交；出现问题时发布修复版本。

## 2. 前置条件

| 项目 | 版本 / 命令 | 说明 |
| --- | --- | --- |
| Node.js | `24.19.0`（`.nvmrc`） | `scripts/toolchain-pin.test.mjs` 校验 CI 与本地 pin 一致 |
| Rust | `1.101.0`（`rust-toolchain.toml`） | 同上，CI 的 `dtolnay/rust-toolchain` 必须匹配 |
| Git hooks | `npm run hooks:install` | `npm install` 的 `prepare` 也会调用；`CI=true` 时自动跳过 |
| 更新签名密钥 | GitHub Actions secret `FLOWDESK_UPDATE_SIGNING_KEY` | 更新清单 Ed25519 私钥（base64 PKCS8 DER 或 32 字节 seed）。用 `node scripts/update-manifest.mjs keygen --write-public-key update-public-key.txt` 生成并替换仓库公钥（32 字节 base64）后写入 secret；私钥不入库 |

`scripts/install-git-hooks.mjs` 将仓库级 `core.hooksPath` 指向 `.githooks`。不希望在本地启用时设置 `FLOWDESK_DOC_GATE=none` 可只豁免文档门槛，提交信息与发布文件白名单检查仍生效。

## 3. 分支与发布节奏

- 日常开发直接进入 `main`；较大的发布可从 `main` 拉出短期分支 `vX.Y.Z`，在分支上完成两阶段发布，先推分支验证，再合并回 `main` 并推 tag。
- 建议节奏：patch 修复每 1–2 周发布一次；功能按批合并，攒够一组后发 minor；只有明确不兼容变更才升 major。
- 预发布版本使用 SemVer 后缀（如 `3.9.0-rc.1`），`validate-release-version.mjs` 接受 `-` 预发布与 `+` 构建元数据；发布工作流会给预发布版本设置 `prerelease=true`，且不会更新 GitHub 的 Latest 标记。
- tag 名固定为 `v<version>`（与 `version` 文件内容一致）。

## 4. 版本锚点（发布提交的 12 个文件）

| 文件 | 位置 / 规则 |
| --- | --- |
| `version` | 唯一版本源，内容为 `X.Y.Z`（允许预发布后缀） |
| `package.json` | 顶层 `version` |
| `package-lock.json` | 顶层 `version` 与 `packages[""].version` |
| `Cargo.toml` | `[package]`（workspace 根包 `flowdesk`），不改 `[workspace.package]` 或依赖 |
| `src-tauri/Cargo.toml` | `flowdesk-desktop` 的 `version` |
| `Cargo.lock` | 只允许修改根包 `flowdesk` 与 `flowdesk-desktop` 的 `version` 行；其余依赖变化会被校验拒绝 |
| `src-tauri/tauri.conf.json` | 顶层 `version`（保留内联数组等原格式，不整体重排 JSON） |
| `static/icon/app.rc` | `FILEVERSION` 与 `PRODUCTVERSION` |
| `README.md` | `/api/version` 示例与项目结构 `version # X` |
| `DEVELOPMENT.md` | 「版本号目前为 \`X\`」 |
| `CHANGELOG.md` | 目标版本小节 `## [X.Y.Z]` 非空 |
| `RELEASE.md` | 整理后的 Release 正文 |

`scripts/check-release-version.mjs` 校验上述全部锚点、`RELEASE.md` 结构与提交链接；`scripts/validate-release-version.mjs` 在 CI 中同时复核发布提交的文件白名单、提交主题、非合并提交、tag 提交身份与 `Cargo.lock` 是否只有根包版本变化。旧历史中的 `release: bump version to ...` 提交不是新规则下的合法发布提交。

## 5. `CHANGELOG.md` 与 `RELEASE.md`

### CHANGELOG.md

- 开发期间把用户可见变更写入顶部 `## [Unreleased]` 小节，条目格式沿用现有 `- (scope) 中文说明。`，功能性提交顺手更新。
- 发布前运行 `node scripts/changelog.mjs --from v<旧版本> --to HEAD` 可列出区间内的 Conventional Commits 草稿（含 8 位短哈希链接）；它只读打印，不写文件，`--all` 会包含 `test`/`chore` 等类型。
- Pass 1 的 `scripts/release.mjs` 会把 `## [Unreleased]` 改名为 `## [X.Y.Z]`；没有 `[Unreleased]` 且当前版本未 bump 时会中止并提示先整理未发布条目。

### RELEASE.md（GitHub Release 正文）

严格按 `.agents/skills/flowdesk-release/release_template.md`：

```markdown
# FlowDesk vX.Y.Z

> 一段中文概述（可多行，每行以 `> ` 开头）。
>
> Released: YYYY-MM-DD

---

## 分类标题

- **用户可读标题** — 具体变化与影响 | [`8位小写哈希`](https://github.com/muutot/FlowDesk/commit/8位小写哈希)

---

## 构建产物

- **主程序**: `flowdesk-desktop.exe`
- **NSIS 安装包**: `FlowDesk_X.Y.Z_x64-setup.exe`
- **校验和**: `sha256sums.txt`
```

校验规则（`scripts/check-release-version.mjs` 的 `releaseNotesErrors` / `commitLinkErrors`）：

- 标题必须为 `# FlowDesk vX.Y.Z`，摘要引用块下方必须有 `> Released: YYYY-MM-DD` 且日期合法；`---` 分隔符齐全。
- 至少一个内容小节；每个非空行必须是 `- **标题** — 说明 | [\`8hex\`](https://github.com/muutot/FlowDesk/commit/8hex)` 格式，多个提交用空格追加链接。
- 提交短哈希在完整克隆中必须存在、唯一，并且是发布提交的祖先；不要编造或引用其他仓库的提交。
- 末尾 `## 构建产物` 只列出上面三个文件名，安装包文件名中的版本必须等于目标版本，不得残留旧版安装包名。
- 禁止粘贴原始 `## [` changelog 标题、旧仓库 `muutot/keymouse_monitor` 链接或非规范链接。

## 6. 发布前检查

在最终代码树（包含所有待发布提交）上、普通输出目录中运行：

```powershell
npm run check                  # tsc --noEmit + Vitest（含脚本与文档一致性测试）
cargo test --workspace --locked
```

需要格式化前端时先 `npm run format` 并单独提交，再进入发布流程。

## 7. 两阶段本地发布

先确认工作区状态：`scripts/release.mjs` 允许 12 个发布文件存在未提交改动，其他文件（未跟踪或已修改/暂存）存在时直接拒绝。脚本拒绝 detached HEAD，不 push。

### Pass 1：bump 并生成待整理的 `RELEASE.md`

```powershell
node scripts/release.mjs 3.9.0            # 指定版本
node scripts/release.mjs patch            # 3.8.0 -> 3.8.1
node scripts/release.mjs minor            # 3.8.0 -> 3.9.0
node scripts/release.mjs major            # 3.8.0 -> 4.0.0
node scripts/release.mjs --dry-run 3.9.0  # 只写版本文件，不校验提交/不提交/不打 tag
```

脚本先检查预发布门槛（`npm run check`、`cargo metadata --locked --format-version 1`，可用 `--skip-checks` 跳过），再在内存中计算全部版本文件并写盘。若 `RELEASE.md` 仍是旧版本：打印需要整理的提示并以退出码 **0** 结束，**不提交、不打 tag**，bump 后的文件留在工作区等待整理。若其他锚点或 `CHANGELOG.md` 有错：恢复原始文件并以退出码 1 失败。版本已是目标版本时保持幂等。

### 两次 Pass 之间：整理 `RELEASE.md`

结合 `CHANGELOG.md`、`node scripts/changelog.mjs --from v<旧版本> --to HEAD` 与代码 diff，按模板写 `RELEASE.md`。只写面向用户的变化、影响与必要的兼容说明；不要提交 `RELEASE.md`，Pass 2 会把它与版本文件一起放进发布提交。

### Pass 2：校验、提交并打 tag

```powershell
node scripts/release.mjs 3.9.0
```

脚本重新校验全部锚点与 `RELEASE.md`，只暂存 12 个发布文件并再次确认暂存区白名单，提交 `chore(release): bump version to 3.9.0`，核对 HEAD 主题后创建 annotated tag `v3.9.0`。若同名 tag 已存在但不指向当前发布提交，脚本拒绝并提示手动处理。

### 推送（手动）

脚本不 push。**先推分支，再推 tag**（tag 才会触发发布工作流）：

```powershell
git push origin refs/heads/main
git push origin refs/tags/v3.9.0
```

在短期发布分支上时推送 `refs/heads/<branch>`，验证通过后合并回 `main`。

## 8. CI 发布工作流

`.github/workflows/release.yml` 由 tag push（匹配 `v[0-9]+.[0-9]+.[0-9]+*`）或 `workflow_dispatch`（输入版本号）触发，默认权限 `contents: read`，只有发布任务提升为 `contents: write`：

1. **resolve**（ubuntu）：`node scripts/validate-release-version.mjs --resolve` 解析并锁定 `release_sha`，校验 tag 身份、版本锚点、`RELEASE.md` 正文与链接、`Cargo.lock` 根包版本、发布提交主题与 12 文件白名单、非合并提交；输出 `release_tag`、`release_sha`、`version`、`prerelease`。手动触发时以输入版本解析已有 tag，不会移动或新建 tag；若 tag 指向的提交与输入版本不符则失败。
2. **verify-frontend**（windows）：检出同一 `release_sha`，`npm ci` 后运行 `npm run check`。
3. **verify-rust**（windows）：检出同一 `release_sha`，`cargo test --workspace --locked` 并检查 `cargo metadata --locked`。
4. **build**（windows）：检出同一 `release_sha`，运行 `check-release-version.mjs` 与 `--notes-file release_notes.md`，`npm run dist` 生成 exe 与 NSIS 安装包；保留原有的 `dumpbin` AVX-512 守卫、带 `FLOWDESK_REQUIRE_TRAY_VISIBLE=1` 的 IPC 冒烟测试和 `release-guard.mjs checksums` 生成 `sha256sums.txt`。随后用 secret `FLOWDESK_UPDATE_SIGNING_KEY` 运行 `scripts/update-manifest.mjs sign`，校验私钥与仓库 `update-public-key.txt` 匹配，生成并签名 `target/release/update/latest.json` 与 `latest.json.sig`；缺少 secret 或密钥不匹配时构建失败。上传 exe、NSIS 安装包、`sha256sums.txt`、`release_notes.md`、`latest.json`、`latest.json.sig` 临时 artifact。
5. **release**（ubuntu）：下载 artifact，核对文件存在且恰有一个名为 `FlowDesk_<version>_x64-setup.exe` 的安装包，以及 `latest.json` / `latest.json.sig` 非空，用 `softprops/action-gh-release` 创建 **draft** Release（`name: Release v<version>`、`body_path: release_notes.md`、预发布时 `prerelease: true`）并上传 `flowdesk-desktop.exe`、安装包、`sha256sums.txt`、`latest.json` 与 `latest.json.sig`。
6. **publish**（ubuntu）：仅当 resolve、verify-frontend、verify-rust、build、release 全部成功时执行；先用 `gh release view --json assets` 确认五个预期产物（exe、NSIS 安装包、`sha256sums.txt`、`latest.json`、`latest.json.sig`）全部存在，再 `gh release edit --draft=false` 公开；正式版本带 `--latest`，预发布版本不带。

任一校验、测试或构建失败时不会进入 `publish`，Release 保持 draft 或未创建。

## 9. 失败处理与回滚

| 阶段 | 处理 |
| --- | --- |
| tag 尚未推送 | `git tag -d vX.Y.Z`；必要时 `git reset --hard HEAD~1` 或 `git reset --soft HEAD~1` 后修正并重跑两阶段流程 |
| tag 已推送、CI 失败且未发布 | 删除远端 tag（`git push origin :refs/tags/vX.Y.Z`）并删除对应 draft Release，修复问题并**单独提交**（不要修改旧发布提交），再重新走两阶段流程生成新的发布提交与 tag |
| Release 已发布 | 不重写历史、不强推 tag；修复进入下一个 patch 版本。必须撤回时先在 GitHub 删除该 Release 与远端 tag，再发布修复版本 |
| 手动触发时目标 tag 不存在/版本不匹配 | resolve 直接失败；先按两阶段流程创建合法发布提交与 tag，再触发工作流 |

不要用 `git rebase`/`git push --force` 清理发布提交：发布正文里的提交链接依赖历史可达性，仓库历史中仍有早期重写遗留的备份引用，重写会破坏链接与发布延续性。

## 10. 本地 Git Hooks

`npm run hooks:install`（或 `npm install` 的 `prepare`）设置 `core.hooksPath=.githooks`，启用：

- **commit-msg**（`scripts/hooks/commit-msg.mjs`）：校验 Conventional Commits 英文小写祈使句主题；允许 `Merge`/`Revert`/autosquash 前缀跳过。CI 在 PR 上以 `--range <base.sha>..HEAD` 运行同一规则。
- **pre-commit**（`scripts/hooks/pre-commit.mjs`）：
  1. `git diff --cached --check` 检查空白错误与冲突标记；
  2. 对暂存的前端文件运行 Prettier `--check`（未安装 Prettier 时提示跳过）；
  3. 暂存区包含 `version` 变更时，要求暂存的全部文件都属于 12 个发布文件；
  4. 文档同步门槛：修改既有源码给提醒；新增或删除源码文件且没有同时改动文档时阻止提交（`README.md` / `DEVELOPMENT.md` / `CHANGELOG.md` 等），确认不需要更新时用 `FLOWDESK_DOC_GATE=none` 豁免。

`CI=true` 时安装脚本自动跳过，不改写 CI 的 `core.hooksPath`。

## 11. 更新清单签名与密钥

应用内更新只信任仓库跟踪的 Ed25519 公钥 `update-public-key.txt`（32 字节原始公钥的 base64），并在解析 JSON 之前验证 `latest.json` 原始字节的 `latest.json.sig` 签名。清单包含版本、tag、发布时间、更新说明以及 NSIS/便携产物的 URL、大小与 SHA-256；`sha256sums.txt` 必须与清单中的安装包哈希一致。下载后的暂存安装包与元数据在安装前会再次按同一公钥复验，因此签名密钥只用于防篡改与防降级，不代表 Windows 发布者身份。

- 生成密钥对并替换仓库公钥：`node scripts/update-manifest.mjs keygen --write-public-key update-public-key.txt`。命令会把私钥打印到终端（base64 PKCS8 DER），请只把它保存到 GitHub Actions secret `FLOWDESK_UPDATE_SIGNING_KEY`，不要提交到仓库、issue 或日志。
- 签名由发布工作流 build 任务执行：`node scripts/update-manifest.mjs sign --version <X.Y.Z> --tag v<X.Y.Z> --notes-file release_notes.md --checksums sha256sums.txt --installer <安装包> --portable target/release/flowdesk-desktop.exe --output-dir target/release/update`。脚本会拒绝版本/tag 不一致、安装包命名不符、校验和不匹配、缺失 secret 或与 `update-public-key.txt` 不匹配的私钥；输出 `latest.json` 与 `latest.json.sig` 必须随 Release 一起上传。
- 轮换密钥：重新运行 `keygen` 更新 `update-public-key.txt` 与 secret，提交并发布一个包含新公钥的版本；旧版本内置旧公钥，无法验证新密钥签名的清单，因此轮换需要过渡版本或接受旧版本检查更新失败。
- 本地或 fork 的普通构建不签名清单；只有发布 tag 触发的 release 工作流需要该 secret。

## 12. 代码签名说明

当前发布产物未做 Authenticode 代码签名，Windows SmartScreen 可能对首次下载的 `FlowDesk_X.Y.Z_x64-setup.exe` 提示未知发布者。应用内更新清单的 Ed25519 签名只防篡改/防降级，不等于 Authenticode 代码签名，也不会消除 SmartScreen 提示；是否购买代码签名证书是单独的成本/身份决策。若后续引入 Authenticode 签名证书，应在签名后的构建产物上生成 `sha256sums.txt` 并保持 `RELEASE.md` 的产物文件名不变；现有校验脚本与更新清单签名流程不依赖 Authenticode 签名状态。

## 13. 范围说明

本流程不包含 GitCode 或其他镜像平台的同步、自动发布或 tag 推送；如需这类镜像，应作为独立工作流接入，不能修改本仓库的发布提交白名单或 `RELEASE.md` 校验规则。
