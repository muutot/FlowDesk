// Pure validation of the FlowDesk commit-message contract.
// Rules live in .agents/skills/flowdesk-release/SKILL.md and DEVELOPMENT.md.
// No git or filesystem access here so the rules stay unit-testable.

export const TYPES = [
  "feat",
  "fix",
  "docs",
  "refactor",
  "style",
  "perf",
  "test",
  "chore",
  "build",
  "ci",
  "revert",
];

const SUBJECT_PATTERN =
  /^([a-z]+)(?:\(([^)]*)\))?(!)?: (.+)$/;
const SCOPE_PATTERN = /^[a-z][a-z0-9,-]*$/;
const LOWERCASE_START = /^[a-z]/;
const CJK_PATTERN =
  /[\u3000-\u303F\u3400-\u4DBF\u4E00-\u9FFF\uF900-\uFAFF\uFF00-\uFFEF]/;
const SKIPPED_PREFIXES = [
  "Merge ",
  "Revert \"",
  "Revert ",
  "fixup! ",
  "squash! ",
  "amend! ",
];

/**
 * Validates one commit message against the FlowDesk conventional-commit
 * contract (English, lowercase imperative summary). Returns blocking errors
 * and advisory warnings so hooks and CI can report both.
 */
export function validateCommitMessage(message) {
  const errors = [];
  const warnings = [];
  const text = String(message ?? "").replace(/\r\n/g, "\n");
  const subject = (text.split("\n")[0] ?? "").trim();
  if (SKIPPED_PREFIXES.some((prefix) => subject.startsWith(prefix))) {
    return { errors, warnings, skipped: true };
  }
  const match = subject.match(SUBJECT_PATTERN);
  if (!match) {
    errors.push("subject must follow <type>[(<scope>)][!]: <summary>");
    errors.push('example: "feat(todos): add Markdown export"');
    return { errors, warnings, skipped: false };
  }
  const [, type, scope, breaking, summary] = match;
  if (!TYPES.includes(type)) {
    errors.push(`type "${type}" is not one of: ${TYPES.join(", ")}`);
  }
  if (scope !== undefined) {
    if (!scope) {
      errors.push("scope must not be empty; omit the parentheses instead");
    } else if (!SCOPE_PATTERN.test(scope)) {
      errors.push(
        `scope "${scope}" must be lowercase, e.g. (todos) or (ui,release)`,
      );
    }
  }
  if (!summary.trim()) {
    errors.push("the subject needs a summary after the colon");
  } else if (!LOWERCASE_START.test(summary)) {
    errors.push(
      `summary must start with a lowercase imperative word: "${summary}"`,
    );
  }
  if (CJK_PATTERN.test(text)) {
    errors.push("commit messages must be English only (CJK characters found)");
  }
  return { errors, warnings, skipped: false, type, scope, breaking: Boolean(breaking), summary };
}

/** Formats validation errors for hook or CI output. */
export function formatCommitErrors(sha, subject, errors) {
  const lines = [];
  if (sha) lines.push(`${sha.slice(0, 8)} ${subject}`);
  else lines.push(subject);
  for (const error of errors) lines.push(`  - ${error}`);
  return lines.join("\n");
}
