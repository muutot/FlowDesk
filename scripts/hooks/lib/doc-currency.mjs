// Documentation currency gate helpers for the FlowDesk pre-commit hook.
// Maps staged source files to the docs that probably need an update. The gate
// is a reminder for edits and a judgement call for added/removed source files.

export const SUGGESTED_DOCS = ["README.md", "DEVELOPMENT.md", "CHANGELOG.md"];

const DOC_FILES = new Set([
  ...SUGGESTED_DOCS,
  "AGENTS.md",
  "RELEASE.md",
  "docs/RELEASE.md",
]);
const IGNORED_PREFIXES = [
  ".agents/skills/",
  "docs/",
  ".github/",
  "scripts/",
  ".githooks/",
  ".claude/",
];
// `.mjs` files under frontend/ are test source-reader helpers, not app code.
const FRONTEND_SOURCE = /^frontend\/.*\.(?:[jt]sx?|css)$/i;
const RUST_SOURCE =
  /^(?:src|src-tauri|logging|db|todo|activity|capture|common|rawinput|tools)\/.*\.rs$/i;
const CAPABILITY_SOURCE = /^src-tauri\/capabilities\/.*\.json$/i;

export function isDocumentationPath(path) {
  return (
    DOC_FILES.has(path) ||
    path.startsWith(".agents/skills/") ||
    path.startsWith("docs/")
  );
}

function isTestPath(path) {
  if (/(^|\/)tests?\//i.test(path)) return true;
  if (/\.(test|spec)\.[cm]?[jt]sx?$/i.test(path)) return true;
  if (/(^|\/)tests?\.rs$/i.test(path)) return true;
  if (/_tests?\.rs$/i.test(path)) return true;
  return false;
}

/** True when the path is application source that README/DEVELOPMENT describe. */
export function isDocumentedSource(path) {
  if (isDocumentationPath(path)) return false;
  if (IGNORED_PREFIXES.some((prefix) => path.startsWith(prefix))) return false;
  if (isTestPath(path)) return false;
  if (FRONTEND_SOURCE.test(path)) return !path.endsWith(".d.ts");
  if (CAPABILITY_SOURCE.test(path)) return true;
  return RUST_SOURCE.test(path);
}

export function candidateDocs() {
  return [...SUGGESTED_DOCS];
}

/**
 * Classifies the documentation currency gate for one staged change set.
 * - not-applicable: no documented source touched
 * - satisfied: a documentation path is staged as well
 * - missing: a source file was added or removed without a documentation change
 * - reminder: source edited only; whether docs need an update is a judgement call
 */
export function evaluateDocGate({ stagedPaths, addedOrRemovedPaths }) {
  const source = stagedPaths.filter(isDocumentedSource);
  if (source.length === 0) return { status: "not-applicable", refs: [] };
  const refs = candidateDocs();
  const referencesTouched = stagedPaths.filter(isDocumentationPath);
  if (referencesTouched.length > 0) {
    return { status: "satisfied", refs, source, referencesTouched };
  }
  const structural = addedOrRemovedPaths.filter(isDocumentedSource);
  if (structural.length > 0) {
    return { status: "missing", refs, source, structural };
  }
  return { status: "reminder", refs, source };
}
