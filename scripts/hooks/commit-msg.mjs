// FlowDesk commit-msg hook and CI commit-range linter.
// Usage:
//   node scripts/hooks/commit-msg.mjs <message-file>   (git commit-msg hook)
//   node scripts/hooks/commit-msg.mjs --range <rev-range>  (CI PR lint)
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

import {
  formatCommitErrors,
  validateCommitMessage,
} from "./lib/commit-message.mjs";

function lintMessageFile(messageFile) {
  if (!messageFile) {
    console.error("commit-msg gate: no message file argument");
    process.exit(2);
  }
  const result = validateCommitMessage(readFileSync(messageFile, "utf8"));
  if (result.skipped) return;
  for (const warning of result.warnings) {
    console.warn(`  commit-msg warning: ${warning}`);
  }
  if (result.errors.length === 0) return;
  console.error("");
  console.error("commit-msg gate (.agents/skills/flowdesk-release/SKILL.md): message rejected");
  for (const error of result.errors) console.error(`  - ${error}`);
  console.error("");
  console.error("  format: <type>(<scope>): <english lowercase summary>");
  console.error("  example: feat(todos): add Markdown export");
  console.error("  fix the message and retry; --no-verify stays a deliberate exception.");
  process.exit(1);
}

function lintRange(range) {
  if (!range) {
    console.error("commit-msg --range requires a git revision range");
    process.exit(2);
  }
  let shas;
  try {
    shas = execFileSync("git", ["rev-list", "--no-merges", range], {
      encoding: "utf8",
      stdio: ["ignore", "pipe", "pipe"],
    })
      .split("\n")
      .map((line) => line.trim())
      .filter(Boolean);
  } catch (error) {
    console.error(
      `commit-msg: could not list commits in ${range}: ${
        error instanceof Error ? error.message : String(error)
      }`,
    );
    process.exit(2);
  }
  const failures = [];
  for (const sha of shas) {
    const message = execFileSync("git", ["log", "-1", "--format=%B", sha], {
      encoding: "utf8",
      stdio: ["ignore", "pipe", "pipe"],
    });
    const subject = (message.split("\n")[0] ?? "").trim();
    const result = validateCommitMessage(message);
    if (result.skipped || result.errors.length === 0) continue;
    failures.push(formatCommitErrors(sha, subject, result.errors));
  }
  if (failures.length === 0) {
    console.log(`commit-msg: ${shas.length} commit(s) in ${range} follow the convention`);
    return;
  }
  console.error("commit-msg gate: invalid commit messages in range:");
  console.error(failures.join("\n\n"));
  process.exit(1);
}

if (
  process.argv[1] &&
  pathToFileURL(path.resolve(process.argv[1])).href === import.meta.url
) {
  const args = process.argv.slice(2);
  if (args[0] === "--range") lintRange(args[1]);
  else lintMessageFile(args[0]);
}
