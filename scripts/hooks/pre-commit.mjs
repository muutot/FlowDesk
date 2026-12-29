// FlowDesk pre-commit gate. Rules: .agents/skills/flowdesk-release/SKILL.md
// and DEVELOPMENT.md. Installed through core.hooksPath by
// scripts/install-git-hooks.mjs.
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { join } from "node:path";

import { RELEASE_FILES } from "../release.mjs";
import { evaluateDocGate } from "./lib/doc-currency.mjs";

const root = execFileSync("git", ["rev-parse", "--show-toplevel"], {
  encoding: "utf8",
}).trim();

function git(args) {
  return execFileSync("git", args, { cwd: root, encoding: "utf8" });
}

function attempt(run) {
  try {
    return { ok: true, output: run(), code: null };
  } catch (error) {
    return {
      ok: false,
      output: String(error.stdout ?? "") + String(error.stderr ?? ""),
      code: error.code ?? null,
    };
  }
}

function stagedPaths(args) {
  return git(args)
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean);
}

const staged = stagedPaths(["diff", "--cached", "--name-only"]);
const addedOrRemoved = stagedPaths([
  "diff",
  "--cached",
  "--diff-filter=AD",
  "--name-only",
]);
const results = [];
const failures = [];
const notes = [];

// 1. Whitespace errors and unresolved conflict markers in the staged diff.
const whitespace = attempt(() => git(["diff", "--cached", "--check"]));
if (whitespace.ok) {
  results.push(["ok", "staged diff: no whitespace errors or conflict markers"]);
} else {
  results.push(["fail", "staged diff"]);
  failures.push(whitespace.output.trim());
}

// 2. Prettier formatting of staged frontend files it owns.
const PRETTIER_FILE = /^(?:frontend\/.*\.(?:[cm]?[jt]sx?|css)|vite\.config\.ts)$/i;
const prettierFiles = staged.filter(
  (path) =>
    PRETTIER_FILE.test(path) &&
    !path.endsWith(".d.ts") &&
    existsSync(join(root, path)),
);
const prettierBin = join(root, "node_modules", "prettier", "bin", "prettier.cjs");
if (prettierFiles.length === 0) {
  results.push(["skip", "prettier: no staged frontend file"]);
} else if (!existsSync(prettierBin)) {
  results.push(["note", "prettier: not installed, run npm install to enable this check"]);
} else {
  const formatted = attempt(() =>
    execFileSync(process.execPath, [prettierBin, "--check", ...prettierFiles], {
      cwd: root,
      encoding: "utf8",
    }),
  );
  if (formatted.ok) {
    results.push([
      "ok",
      `prettier: ${prettierFiles.length} staged frontend file(s) formatted`,
    ]);
  } else {
    results.push(["fail", "prettier"]);
    failures.push(
      formatted.output.trim() +
        `\n  run: npx prettier --write ${prettierFiles.join(" ")}`,
    );
  }
}

// 3. A release commit must only carry the release files.
const versionStaged = staged.includes("version");
let versionBumped = false;
if (versionStaged) {
  const before = attempt(() => git(["show", "HEAD:version"]));
  const after = attempt(() => git(["show", ":version"]));
  versionBumped = before.output.trim() !== after.output.trim();
}
if (!versionBumped) {
  results.push(["skip", "release commit: no version bump staged"]);
} else {
  const stray = staged.filter((path) => !RELEASE_FILES.includes(path));
  if (stray.length === 0) {
    results.push(["ok", "release commit: only release files staged"]);
  } else {
    results.push(["fail", "release commit"]);
    failures.push(
      "a version bump may only be committed with the release files: " +
        RELEASE_FILES.join(", ") +
        "\n  also staged: " +
        stray.join(", ") +
        "\n  commit the other changes first (see .agents/skills/flowdesk-release/SKILL.md)",
    );
  }
  notes.push(
    "release check: run node scripts/check-release-version.mjs after committing, then push the tag",
  );
}

// 4. Documentation currency gate.
const gate = evaluateDocGate({
  stagedPaths: staged,
  addedOrRemovedPaths: addedOrRemoved,
});
if (gate.status === "not-applicable") {
  results.push(["skip", "documentation currency: no documented source staged"]);
} else if (gate.status === "satisfied") {
  results.push([
    "ok",
    "documentation currency: " + gate.referencesTouched.join(", "),
  ]);
} else if (gate.status === "reminder") {
  notes.push(
    `documentation currency: ${gate.source.length} source file(s) changed; update ` +
      `${gate.refs.join(" / ")} if behavior or structure changed`,
  );
} else if (process.env.FLOWDESK_DOC_GATE === "none") {
  notes.push("documentation currency: waived by FLOWDESK_DOC_GATE=none");
} else {
  results.push(["fail", "documentation currency"]);
  failures.push(
    "new or removed source files need a documentation update:\n  " +
      gate.structural.join("\n  ") +
      "\n  update " +
      gate.refs.join(" / ") +
      ", or set FLOWDESK_DOC_GATE=none when none of them needs a change",
  );
}

console.log("");
console.log("pre-commit gate (.agents/skills/flowdesk-release/SKILL.md)");
for (const [state, label] of results) {
  console.log("  " + state.padEnd(4) + " " + label);
}
for (const note of notes) console.log("  note " + note);
console.log("");
if (failures.length === 0) process.exit(0);
for (const failure of failures) console.log("  " + failure.split("\n").join("\n  "));
console.log("");
console.log("  commit rejected; fix the items above or use --no-verify deliberately.");
process.exit(1);
