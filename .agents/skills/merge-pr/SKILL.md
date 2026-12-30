---
name: merge-pr
description: Use when merging, landing, or batch-merging open pull requests in muutot/FlowDesk, especially Dependabot dependency bumps. Covers the user's binding rules (squash only, commit message = PR title + blank line + PR body verbatim, correctness = PR CI complete on latest main + AI logic review with no local CI), refreshing the PR base, gate polling, flaky-test reruns, and the gh pr merge command pattern.
---

# FlowDesk Merge PR Skill

本技能总结 muutot/FlowDesk 合并 PR 的固定做法，来自 2026-12-30 一次性合并 12 个 Dependabot PR 的实战。适用场景：合并一个或一批已开的 PR 到 `main`。

## 用户规则（硬性）

1. **多提交合入一律 squash**。保持线性历史，不使用 merge commit。
2. **squash 提交信息 = PR 标题（首行）+ 空行 + PR 描述原文（PR body 逐字节照抄）**。Dependabot 的 body 带 `<details>` HTML（Release notes / Commits 列表，常见 6–17 KB，个别更短）也原样保留，不要裁剪或改写成摘要。GitHub 产物就是 `title\n\nbody`，不带 `(#N)` 后缀。
3. **正确性验证只有两方面**，不需要本地跑 CI：
   - (a) PR CI 完整通过：PR 分支更新到最新 `main` 后的当前 head 上，`test` 作业所有步骤 success；
   - (b) AI 代码逻辑验证：读 diff、上游发布说明、锁文件变化，判断变更正确且无破坏。
   不本地 `npm ci`、不本地 `cargo test`、不本地构建。
4. **用词**：回复用户和 PR 评论里不要用 “rebase” 这个词，统一说“刷新 base / 更新 PR 分支到最新 main / 同步分支”。Dependabot PR 的触发评论只用 `@dependabot recreate`。已发出的旧评论不重写、不删。命令必需的 flag 照写（见第 1 步）。
5. 合并只做仓库远端操作；不动本地工作区、不动用户正在运行的 app、数据库、ACL（见 `AGENTS.md`）。

## 禁止事项

- 不用 `gh pr merge --auto`、不评论 `@dependabot merge`：自动合并不经过本流程闸门。
- 不手工改锁文件（`Cargo.lock`、`package-lock.json`）来解决冲突，改用 `@dependabot recreate` 让机器人重新生成。
- 不执行不带 `--rebase` 的 `gh pr update-branch`：那样会生成 merge commit。
- 不在本地工作区执行 `git pull` / `reset` / `checkout` / `merge` / `stash`：工作区常有另一会话的 staged 改动（如 `.claude/launch.json`）。
- 不重写已合并的历史（例如某条提交只有标题也保持原样）。

## 环境事实

- 仓库 `muutot/FlowDesk`，PR 的 CI 是 `.github/workflows/ci.yml`（windows-latest，job `test`）：Install frontend（`npm ci`）→ Lint commit messages（仅 `pull_request` 事件）→ Check frontend（`npm run check`）→ Run Rust tests（`cargo test --workspace --locked`）。
- `release.yml` 只在 tag / `workflow_dispatch` 触发，PR CI 不覆盖发布流程。
- 仓库设置：`allow_auto_merge=false`、`allow_squash_merge=true`、`delete_branch_on_merge=false`；squash 默认 `COMMIT_OR_PR_TITLE` + `COMMIT_MESSAGES`（不带 PR 描述）。所以必须显式 `--subject` + `--body-file` + `--delete-branch`。
- `main` 没有分支保护；`main` 推送 CI 有 concurrency group，中间运行会被取消。**每个 PR 合完必须等 `main` 推送 CI 绿再做下一个**。
- 网络不稳：`Post ".../graphql": EOF`、`net/http: TLS handshake timeout`、连接重置都出现过。所有 `gh` 调用都包重试循环（如 5 次、间隔 6s），空响应/报错一律当作失败重试。

## 单 PR 标准流程

### 0. 读状态

```bash
N=<PR号>
gh pr view $N -R muutot/FlowDesk --json number,title,state,isDraft,mergeable,mergeStateStatus,headRefOid,baseRefOid,updatedAt
```

记下 `headRefOid`。若 `state` 已是 MERGED 则跳过；`baseRefOid` 落后于当前 `main`（`mergeStateStatus` 为 BEHIND 等）就先做第 1 步。

### 1. 刷新 base（把 PR 分支更新到最新 main）

优先对 Dependabot PR 评论：

```bash
gh pr comment $N -R muutot/FlowDesk --body "@dependabot recreate"
```

`recreate` 会重新生成分支和锁文件，能干净解决锁文件冲突。非 Dependabot PR 或无响应时用服务端更新：

```bash
gh pr update-branch $N -R muutot/FlowDesk --rebase
```

（`--rebase` 是命令必须的 flag，不加会生成 merge commit；文字沟通里不这么说。）

轮询每 ~8s、最长约 5 分钟，直到 `baseRefOid` == 最新 `main`、`headRefOid` 变化且 `mergeStateStatus` 不再是 BEHIND：

```bash
gh pr view $N -R muutot/FlowDesk --json headRefOid,baseRefOid,mergeStateStatus
```

经验：

- `gh pr update-branch --rebase` 可能打印 "PR branch already up-to-date" 但实际已更新 head——以轮询到的 SHA 为准。
- Dependabot 连续响应若干 PR 后会“卡住”（评论无反应）；此时直接 `gh pr update-branch --rebase`。
- 两个 PR 改到 `Cargo.lock` 同一段（如 #7 与 #4 的 `windows-link 0.101.0` 块）时，必须对后合的那个用 `@dependabot recreate` 重新生成锁文件。
- 服务端更新不会在 PR 里留评论。

### 2. AI 代码逻辑验证

- 用 `gh pr diff $N -R muutot/FlowDesk`（或 API 拉文件列表）把 diff 写到工作区外的临时目录（如 `C:/Users/admin/AppData/Local/Temp/flowdesk-pr-merge/`），不要落到仓库里。
- 逐项核对：变更是否只包含预期文件（依赖 bump：manifest + 锁文件）；版本号在 `Cargo.toml` / `src-tauri/Cargo.toml` / `package.json` 与锁文件间一致；锁文件只含该依赖及必要的传递依赖变动；是否跨 major 或有已知破坏性变更（看 release notes）；是否触碰构建脚本、特性开关、平台条件（如 windows-sys / windows-link 版本协同）。
- 有疑点先查上游 release notes / changelog，再决定是否继续。

### 3. 等 PR CI 在最新 head 上完整通过

```bash
gh api repos/muutot/FlowDesk/commits/$HEAD/check-runs --jq '.check_runs[] | "\(.name): \(.status)/\(.conclusion)"'
gh run view <run-id> --json headSha,event,status,conclusion,jobs
```

- 必须看到 `test: completed/success`，且属于刷新 base **之后**的新运行（旧 base 的结果不算）。
- `jobs` 里每个 step 都 success。
- 已知 flaky：`scripts/validate-release-version.test.mjs` 里没有显式 timeout 的两个用例——`:87` "accepts the tagged release commit"、`:211` "push binds the triggering commit…"——偶发超过默认 5000ms（观测到 5645ms、6334ms；同文件 `:142`、`:173` 分别有 30000ms、60000ms timeout）。命中这类超时失败时，用 `gh run rerun <run-id> --failed` 在**同一 head** 重跑并等 success。
- **绝不合并红的 PR**。不是已知 flake 的失败要停下来查原因并报告用户。

### 4. squash 合并

```bash
DIR="C:/Users/admin/AppData/Local/Temp/flowdesk-pr-merge"
mkdir -p "$DIR"
TITLE=$(gh pr view $N -R muutot/FlowDesk --json title --jq .title)
gh pr view $N -R muutot/FlowDesk --json body --jq .body > "$DIR/pr-$N-body.md"
test -s "$DIR/pr-$N-body.md" || { echo "empty body, abort"; exit 1; }
HEAD=$(gh pr view $N -R muutot/FlowDesk --json headRefOid --jq .headRefOid)
gh pr merge $N -R muutot/FlowDesk --squash --delete-branch \
  --subject "$TITLE" --body-file "$DIR/pr-$N-body.md" --match-head-commit "$HEAD"
```

要点：

- 抓 body 也必须走重试循环，写完 `test -s` 确认非空后才能 merge。2026-12-30 的 #7 就是 `gh pr view --json body` 遇到 TLS handshake timeout 写出 0 字节文件，commit 只剩标题（52 字节），body（11187 字节）丢失。
- `--match-head-commit` 防止合并到未验证过的 head。
- 合并前再看一眼 PR CI 仍为 success、`headRefOid` 未变。
- 若 `gh pr merge` 报网络错误，先 `gh pr view $N --json state,mergeCommit` 看是不是其实已经合上了，别盲目重试。

### 5. 合并后核验

1. squash 提交只有一个父提交：`gh api repos/muutot/FlowDesk/commits/<sha> --jq '.parents | length'` == 1。
2. 提交信息与 `title + "\n\n" + body` 逐字节一致：`git log -1 --format=%B <sha>` 或 API 的 `commit.message` 与本地保存的 `pr-$N-body.md` 用 python 对比（注意末尾换行）。
3. 等 `main` 推送 CI `completed/success`：

```bash
gh run list -R muutot/FlowDesk --branch main --event push --limit 3 --json databaseId,headSha,status,conclusion
gh run view <run-id> -R muutot/FlowDesk --json headSha,event,status,conclusion
```

红了先判断是否已知 flake，再 `gh run rerun <run-id> --failed`；绿了才合下一个。

## 分批与冲突经验

- 串行合并：一次只合一个 PR，每个合完等 `main` 推送 CI 绿再继续。
- 顺序按冲突最少排；共享锁文件段的 PR 放后面并用 `recreate` 重新生成。
- 2026-12-30 这批 12 个实际顺序：`#3 → #1 → #10 → #11 → #8 → #12 → #9 → #2 → #5 → #6 → #4 → #7`，最终 `main = e11243e`（基线 `845e769`）。
- 期间出现过的 flake 重跑：`main 845e769` 在 `:87` 失败、`main 2f5431f` 在 `:211` 失败（5645ms）、PR #4 在 `:211` 失败（6334ms），同 head 重跑后均成功。

## 后续可做（需用户同意）

- 把仓库 squash 默认改为 `squash_merge_commit_title=PR_TITLE`、`squash_merge_commit_message=PR_BODY`，降低漏传 body 的风险（当前手动 `--subject/--body-file` 已够用）。
- 给 `scripts/validate-release-version.test.mjs` 的两个无 timeout 用例补显式 timeout（单独 PR）。
