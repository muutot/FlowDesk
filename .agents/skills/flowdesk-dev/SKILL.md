---
name: flowdesk-dev
description: Use when making any code change, debugging, or running checks in the FlowDesk (keymouse_monitor) Tauri + React + Rust project. Covers the workspace hard rules, release-based counting, tray-mode event discipline, data/privacy constraints, schema and version sync, and the required verification commands.
---

# FlowDesk Development Skill

Use this skill whenever you change or investigate code in the FlowDesk / `keymouse_monitor` workspace. It follows the repository's hard rules in `AGENTS.md` and the conventions documented in `DEVELOPMENT.md`; read both files when the task needs detail.

## Before touching files

1. Run `git status --short` and `git diff` (including `--cached`) first. This workspace has had parallel, unrelated uncommitted todo changes; never overwrite or revert them. Report which edits are part of the current task.
2. For audit or debugging claims, verify against real code paths with a reproducible test/probe before fixing. Distinguish confirmed defects from speculation, then fix items one at a time without scope creep.
3. Preserve databases, WAL/SHM files, and unrelated changes. Do not change ACLs, elevate automatically, or operate the user's running app.

## Hard constraints

- No Computer Use, browser automation, UI driving, or input injection into the desktop. Verify through source, logs, tests and CLI only.
- Never close, kill, restart or otherwise operate the user's running application. Isolated, self-terminating CLI instances with separate databases are allowed.
- If workspace outputs carry a Windows Low mandatory label, deploy a copy to an ordinary output folder for verification; do not rewrite labels/ACLs. Running from a normal terminal alone does not fix a Low-labelled exe.
- Keep tray mode event-driven: when no window is visible there must be no WebViews, UI subscriptions, polling timers or animation work. Closing a window destroys the WebView; reopening recreates it.
- Keyboard totals are release-based; keydown only drives optional visual feedback. Mouse release/wheel events must not re-publish totals. Live count events are batched (~8ms) and keep the newest revision; they must not redraw the whole workbench.
- Never store typed text or window titles in analytics; minute activity remains aggregate counts. Failed saves retry and the final save runs before exit; never delete WAL/SHM or clear databases to work around permission errors.

## Where changes belong

- `frontend/` — React/TypeScript UI and pure helper modules; all logic gets colocated `*.test.ts(x)` / `*.test.mjs` tests via Vitest. Strict TS, Prettier formatting, `aria-label`/roles and reduced-motion support. Keep browser preview safe by guarding Tauri calls with `service.desktop`.
- `src-tauri/` — thin `#[tauri::command]` wrappers (`spawn_blocking` for blocking core work), window/tray/single-instance/capabilities, and visibility-scoped UI event tasks. Register new commands in `main.rs`'s `generate_handler!`.
- `src/` — reusable Rust core (listener, runtime, storage, reports, todos, analytics). Keep business algorithms here; desktop commands should stay thin.
- `common/`, `rawinput/`, `tools/` — shared maps/config/crypto, Windows Raw Input backend, CLI verification tools.

## Change checklist

- New IPC command: Rust function, `generate_handler!` registration, camelCase `invoke` call guarded for desktop, error surfaced as `Result<_, String>`, and a smoke/unit test when window or tray behavior is involved.
- New UI: keep it navigable and labelled, respect `prefers-reduced-motion`, reuse existing components, and do not recreate window drag handles over controls.
- Persistence/schema change: update Rust and frontend types plus import/export format together; bump `TODO_SCHEMA_VERSION` only when todo JSON layout changes, add migration coverage for old files, and preserve compatibility with legacy SQLite tables.
- Config or user-visible behavior: update `README.md`; user-visible changes also get a `CHANGELOG.md` entry with the commit hash.
- Version bumps and releases: use the two-pass `node scripts/release.mjs <version|patch|minor|major>` flow instead of editing anchors by hand. It synchronizes the 12 release files (`version`, `package.json`, `package-lock.json`, both `Cargo.toml` files, `Cargo.lock` root packages `flowdesk`/`flowdesk-desktop` only, `src-tauri/tauri.conf.json`, `static/icon/app.rc`, `README.md`, `DEVELOPMENT.md`, `CHANGELOG.md`, `RELEASE.md`) and creates the `chore(release): bump version to X.Y.Z` commit and annotated `vX.Y.Z` tag without pushing or building. Curate `RELEASE.md` from the template in `.agents/skills/flowdesk-release/`; `node scripts/changelog.mjs --from v<old> --to HEAD` prints a read-only commit digest. Full process, CI draft/publish rules and rollback: `docs/RELEASE.md` and the `flowdesk-release` skill. Keep the AVX-512 release guard in CI intact.
- Commit messages: English Conventional Commits (`type(scope): lowercase imperative summary`); allowed types are `feat`, `fix`, `docs`, `refactor`, `style`, `perf`, `test`, `chore`, `build`, `ci`, `revert`. Run `npm run hooks:install` (also wired to `prepare`) to enable `.githooks` commit-msg and pre-commit gates: staged frontend Prettier check, release-file allowlist when `version` is staged, and the documentation-currency reminder/gate (`FLOWDESK_DOC_GATE=none` waives only the structural source-file block).
- Prefer `FlowDesk`/`flowdesk` identifiers; old `keymouse` names remain only in compatibility paths.

## Verification

Run the checks that match the touched layer, from a normal (non-Low-labelled) output directory:

```powershell
npm run check                         # tsc --noEmit and Vitest
npm run build                         # production frontend
cargo test --workspace                # Rust core and desktop tests
cargo build -p flowdesk-desktop --features custom-protocol
npm run test:desktop                  # isolated WebView2 -> IPC -> SQLite smoke test
npm run dist                          # production bundle and installer
```

`npm run test:desktop` spawns a self-terminating instance with `--smoke-test` and a temporary database; it must never touch user data or a running app. Report test results honestly; if a check is skipped or fails, say so explicitly. Finish with a concise list of changed files and the verification performed.
