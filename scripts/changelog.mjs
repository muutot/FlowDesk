// Draft release digest from conventional commits between two revisions.
// Read-only helper for curating CHANGELOG.md / RELEASE.md; it never edits
// files. Usage: node scripts/changelog.mjs --from v3.8.0 --to HEAD [--all]
import { execFileSync } from "node:child_process";
import process from "node:process";
import { pathToFileURL } from "node:url";
import { resolve } from "node:path";

const REPO = "https://github.com/muutot/FlowDesk/commit/";

// Order and labels of the sections the digest prints. Types that are not
// user-visible (test, chore, build, ci, style) are hidden unless --all.
export const GROUPS = [
  { type: "feat", label: "新功能 (feat)" },
  { type: "fix", label: "修复 (fix)" },
  { type: "perf", label: "性能 (perf)" },
  { type: "refactor", label: "重构 (refactor)" },
  { type: "docs", label: "文档 (docs)" },
  { type: "revert", label: "回退 (revert)" },
];
const VISIBLE_TYPES = new Set(GROUPS.map((group) => group.type));
const SKIPPED_PREFIXES = [
  "Merge ",
  'Revert "',
  "fixup! ",
  "squash! ",
  "amend! ",
];

const SUBJECT_PATTERN = /^([a-z]+)(?:\(([^)]*)\))?(!)?: (.+)$/;

/** Splits a conventional subject into type, scope, breaking flag and summary. */
export function parseConventionalSubject(subject) {
  const match = String(subject ?? "").trim().match(SUBJECT_PATTERN);
  if (!match) return null;
  const [, type, scope, bang, summary] = match;
  return {
    type,
    scope: scope || "",
    breaking: Boolean(bang),
    summary: summary.trim(),
  };
}

/**
 * Decides whether one commit belongs in the digest.
 * Release bump commits and non-conventional subjects are always skipped.
 */
export function classifyCommit(commit, { all = false } = {}) {
  const subject = String(commit.subject ?? "").trim();
  if (SKIPPED_PREFIXES.some((prefix) => subject.startsWith(prefix))) {
    return { include: false, reason: "merge/autosquash" };
  }
  const parsed = parseConventionalSubject(subject);
  if (!parsed) return { include: false, reason: "non-conventional" };
  if (parsed.type === "chore" && /^bump version to /.test(parsed.summary)) {
    return { include: false, reason: "release bump" };
  }
  if (!all && !VISIBLE_TYPES.has(parsed.type)) {
    return { include: false, reason: `type ${parsed.type}` };
  }
  const breaking =
    parsed.breaking ||
    /(^|\n)BREAKING[ -]CHANGE:/.test(String(commit.body ?? ""));
  return { include: true, ...parsed, breaking };
}

function oneLine(text) {
  return String(text).replace(/\s+/g, " ").trim().replace(/\|/g, "\\|");
}

function bullet(commit) {
  const hash = commit.hash.slice(0, 8);
  const label = commit.scope || commit.type;
  return `- **${label}** — ${oneLine(commit.summary)} | [\`${hash}\`](${REPO}${hash})`;
}

/** Renders included commits as a grouped markdown draft. */
export function renderDigest(commits, { from, to, all = false } = {}) {
  const included = [];
  const skipped = [];
  for (const commit of commits) {
    const result = classifyCommit(commit, { all });
    if (result.include) included.push({ ...commit, ...result });
    else skipped.push({ ...commit, reason: result.reason });
  }
  const lines = [];
  const range = from && to ? `${from}..${to}` : (to ?? "HEAD");
  lines.push(`<!-- Draft commit digest for ${range}; curate before pasting. -->`);
  lines.push("");
  const breaking = included.filter((commit) => commit.breaking);
  if (breaking.length > 0) {
    lines.push("## 破坏性变更");
    lines.push("");
    for (const commit of breaking) lines.push(bullet(commit));
    lines.push("");
  }
  const usedTypes = new Set();
  for (const commit of included) usedTypes.add(commit.type);
  for (const group of GROUPS) {
    if (!usedTypes.has(group.type)) continue;
    lines.push(`## ${group.label}`);
    lines.push("");
    for (const commit of included.filter((c) => c.type === group.type)) {
      lines.push(bullet(commit));
    }
    lines.push("");
  }
  const misc = included.filter((commit) => !VISIBLE_TYPES.has(commit.type));
  if (misc.length > 0) {
    lines.push("## 其它");
    lines.push("");
    for (const commit of misc) lines.push(bullet(commit));
    lines.push("");
  }
  if (included.length === 0) {
    lines.push("（该区间没有可列出的常规提交）");
    lines.push("");
  }
  lines.push(
    `<!-- ${commits.length} commit(s) in range: ${included.length} listed, ` +
      `${skipped.length} skipped. -->`,
  );
  return {
    text: lines.join("\n"),
    included,
    skipped,
  };
}

export function readCommits(from, to) {
  const format = "%H%x1f%s%x1f%b%x1e";
  const args = ["log", "--no-merges", `--format=${format}`, `${from}..${to}`];
  const raw = execFileSync("git", args, {
    encoding: "utf8",
    maxBuffer: 32 * 1024 * 1024,
  });
  return raw
    .split("\x1e")
    .map((record) => record.replace(/^\r?\n/, ""))
    .filter((record) => record.trim())
    .map((record) => {
      const [hash, subject, ...body] = record.split("\x1f");
      return { hash: hash.trim(), subject: subject ?? "", body: body.join("\x1f") };
    });
}

export function latestTag() {
  try {
    return execFileSync("git", ["describe", "--tags", "--abbrev=0"], {
      encoding: "utf8",
      stdio: ["ignore", "pipe", "ignore"],
    }).trim();
  } catch {
    return null;
  }
}

function usage() {
  return [
    "Usage: node scripts/changelog.mjs [--from <rev>] [--to <rev>] [--all]",
    "",
    "Prints a grouped draft of conventional commits between two revisions.",
    "Defaults: --from = latest tag (or first commit), --to = HEAD.",
    "The output is a starting point for CHANGELOG.md / RELEASE.md curation;",
    "this script never modifies files.",
  ].join("\n");
}

function main(argv) {
  let from = null;
  let to = "HEAD";
  let all = false;
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--help" || arg === "-h") {
      console.log(usage());
      return 0;
    }
    if (arg === "--all") {
      all = true;
      continue;
    }
    if (arg === "--from" || arg === "--to") {
      const value = argv[i + 1];
      if (!value || value.startsWith("--")) {
        console.error(`error: ${arg} needs a revision`);
        return 1;
      }
      if (arg === "--from") from = value;
      else to = value;
      i += 1;
      continue;
    }
    if (arg.startsWith("--from=") || arg.startsWith("--to=")) {
      const [key, ...rest] = arg.split("=");
      const value = rest.join("=");
      if (!value) {
        console.error(`error: ${key} needs a revision`);
        return 1;
      }
      if (key === "--from") from = value;
      else to = value;
      continue;
    }
    console.error(`error: unknown argument ${arg}\n\n${usage()}`);
    return 1;
  }
  if (!from) {
    from = latestTag();
    if (!from) {
      console.error("error: no tag found; pass --from <rev> explicitly");
      return 1;
    }
  }
  let commits;
  try {
    commits = readCommits(from, to);
  } catch (error) {
    console.error(
      `error: cannot read git range ${from}..${to}: ` +
        String(error.stderr ?? error.message ?? error).trim(),
    );
    return 1;
  }
  const digest = renderDigest(commits, { from, to, all });
  console.log(digest.text);
  return 0;
}

if (
  process.argv[1] &&
  pathToFileURL(resolve(process.argv[1])).href === import.meta.url
) {
  process.exitCode = main(process.argv.slice(2));
}
