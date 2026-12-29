// Points core.hooksPath at the committed .githooks directory.
// Wired to npm's `prepare` script so a fresh clone installs the gates after
// npm install; `npm run hooks:install` runs it explicitly.
import { execFileSync } from "node:child_process";
import { chmodSync, existsSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import process from "node:process";
import { fileURLToPath, pathToFileURL } from "node:url";

const DEFAULT_ROOT = dirname(dirname(fileURLToPath(import.meta.url)));

function git(args, root) {
  return execFileSync("git", args, { cwd: root, encoding: "utf8" }).trim();
}

/**
 * Configure `core.hooksPath=.githooks` for one repository. Returns a small
 * result object instead of throwing so npm install never fails because of it.
 */
export function installGitHooks(root = DEFAULT_ROOT, { env = process.env } = {}) {
  if (!existsSync(join(root, ".git"))) {
    return { installed: false, reason: "no .git directory" };
  }
  if (env.CI) {
    return { installed: false, reason: "CI environment" };
  }
  const hooksDir = join(root, ".githooks");
  if (!existsSync(hooksDir)) {
    return { installed: false, reason: "missing .githooks directory" };
  }
  try {
    if (process.platform !== "win32") {
      for (const name of ["pre-commit", "commit-msg"]) {
        const hook = join(hooksDir, name);
        if (existsSync(hook)) chmodSync(hook, 0o755);
      }
    }
    let current = "";
    try {
      current = git(["config", "--get", "core.hooksPath"], root);
    } catch {
      current = "";
    }
    if (current === ".githooks" || current === hooksDir) {
      return { installed: true, already: true, hooksDir };
    }
    if (current) {
      console.warn(`  replacing core.hooksPath ${current} with .githooks`);
    }
    git(["config", "core.hooksPath", ".githooks"], root);
    return { installed: true, already: false, hooksDir };
  } catch (error) {
    return {
      installed: false,
      reason: error instanceof Error ? error.message : String(error),
    };
  }
}

if (
  process.argv[1] &&
  pathToFileURL(resolve(process.argv[1])).href === import.meta.url
) {
  const result = installGitHooks();
  if (result.installed) {
    console.log(
      result.already
        ? `  git hooks already installed: ${result.hooksDir}`
        : `  git hooks installed: ${result.hooksDir} (core.hooksPath=.githooks)`,
    );
  } else {
    console.warn(`  git hooks not installed: ${result.reason}`);
  }
  process.exit(0);
}
