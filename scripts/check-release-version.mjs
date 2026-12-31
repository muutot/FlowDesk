// Verify that the release version is consistent across every shipped manifest,
// that CHANGELOG.md has a non-empty section for it, and that the curated
// RELEASE.md body matches the version and the expected artifacts.
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const DEFAULT_ROOT = path.resolve(
  path.dirname(fileURLToPath(import.meta.url)),
  "..",
);
const RELEASE_REPO_URL = "https://github.com/muutot/FlowDesk/commit/";
const COMMIT_LINK_SOURCE = `\\[\`([0-9a-f]{8})\`\\]\\(${RELEASE_REPO_URL.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}([0-9a-f]{8})\\)`;
const BULLET_SOURCE = `^- \\*\\*[^*]+\\*\\* — .+ \\| (?:\\[\`[0-9a-f]{8}\`\\]\\(${RELEASE_REPO_URL.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}[0-9a-f]{8}\\) ?)+$`;

/** Read the version from a Cargo.toml `[package]` section only. */
export function packageVersion(source, name = "Cargo.toml") {
  const start = source.search(/^\[package\]\s*$/m);
  if (start < 0) throw new Error(`${name}: [package] section not found`);
  // Skip the `[package]` heading itself so its `[` cannot match as the next
  // section heading at offset 0.
  const rest = source.slice(start + 1);
  const nextSection = rest.search(/^\[/m);
  const section = nextSection >= 0 ? rest.slice(0, nextSection) : rest;
  const match = section.match(/^\s*version\s*=\s*"([^"]+)"/m);
  if (!match) throw new Error(`${name}: [package] version field not found`);
  return match[1];
}

/** Read a package's version from a `[[package]]` block in Cargo.lock. */
export function lockfilePackageVersion(
  source,
  packageName,
  name = "Cargo.lock",
) {
  const blocks = source.split(/^\[\[package\]\]\s*$/m);
  for (const block of blocks) {
    const nameMatch = block.match(/^\s*name\s*=\s*"([^"]+)"/m);
    if (nameMatch?.[1] !== packageName) continue;
    const versionMatch = block.match(/^\s*version\s*=\s*"([^"]+)"/m);
    if (!versionMatch) {
      throw new Error(`${name}: package ${packageName} has no version field`);
    }
    return versionMatch[1];
  }
  throw new Error(`${name}: package ${packageName} not found`);
}

/** Convert "2.0.0" -> "2,0,0,0", matching scripts/version_csv.rs (used by scripts/build.rs). */
export function versionCsv(version) {
  const core = String(version).replace(/^v/, "").split(/[-+]/, 1)[0];
  return core.split(".").concat(["0", "0", "0", "0"]).slice(0, 4).join(",");
}

function isCalendarDate(value) {
  const match = value.match(/^(\d{4})-(\d{2})-(\d{2})$/);
  if (!match) return false;
  const date = new Date(`${value}T00:00:00Z`);
  return (
    !Number.isNaN(date.getTime()) && date.toISOString().slice(0, 10) === value
  );
}

function parseSections(text) {
  const sections = [];
  let current = null;
  for (const line of text.split("\n")) {
    const heading = line.match(/^## (.+?)\s*$/);
    if (heading) {
      current = { title: heading[1], lines: [] };
      sections.push(current);
    } else if (current) {
      current.lines.push(line);
    }
  }
  return sections;
}

/**
 * Validate the curated RELEASE.md format against the target version.
 * Returns human-readable errors (empty means valid).
 */
export function releaseNotesErrors(text, version) {
  const errors = [];
  const notes = String(text ?? "").replace(/\r\n/g, "\n");
  const lines = notes.split("\n");
  const firstLine = lines.find((line) => line.trim() !== "") ?? "";
  if (firstLine.trim() !== `# FlowDesk v${version}`) {
    errors.push(`RELEASE.md title must be "# FlowDesk v${version}"`);
  }

  const separatorIndex = lines.findIndex((line) => line.trim() === "---");
  if (separatorIndex < 0) {
    errors.push(
      "RELEASE.md is missing the --- separator after the summary blockquote",
    );
  }
  const headerLines =
    separatorIndex >= 0 ? lines.slice(0, separatorIndex) : lines;
  const released = headerLines
    .join("\n")
    .match(/^> Released: (\d{4}-\d{2}-\d{2})\s*$/m);
  if (!released) {
    errors.push(
      'RELEASE.md summary blockquote must contain "> Released: YYYY-MM-DD"',
    );
  } else if (!isCalendarDate(released[1])) {
    errors.push(
      `RELEASE.md Released date ${released[1]} is not a valid calendar date`,
    );
  }
  const summaryLines = headerLines.filter((line) => {
    const content = line.replace(/^>\s?/, "").trim();
    return line.startsWith(">") && content && !content.startsWith("Released:");
  });
  if (summaryLines.length === 0) {
    errors.push("RELEASE.md needs a blockquote summary line above Released:");
  }

  const sections = parseSections(notes);
  const contentSections = sections.filter(
    (section) => section.title !== "构建产物",
  );
  if (contentSections.length === 0) {
    errors.push("RELEASE.md needs at least one content section (## ...)");
  }
  const bulletPattern = new RegExp(BULLET_SOURCE);
  let bulletCount = 0;
  for (const section of contentSections) {
    const body = section.lines.filter(
      (line) => line.trim() !== "" && line.trim() !== "---",
    );
    if (body.length === 0) {
      errors.push(`RELEASE.md section "## ${section.title}" is empty`);
      continue;
    }
    for (const line of body) {
      if (bulletPattern.test(line)) {
        bulletCount++;
      } else {
        errors.push(
          `RELEASE.md line is not in the curated bullet format: ${line.slice(0, 80)}`,
        );
      }
    }
  }
  if (contentSections.length > 0 && bulletCount === 0) {
    errors.push("RELEASE.md needs at least one commit-linked bullet");
  }

  const expectedInstaller = `FlowDesk_${version}_x64-setup.exe`;
  const expectedAssets = [
    "flowdesk-desktop.exe",
    expectedInstaller,
    "sha256sums.txt",
  ];
  const assetsSection = sections.find(
    (section) => section.title === "构建产物",
  );
  if (!assetsSection) {
    errors.push('RELEASE.md is missing the "## 构建产物" section');
  } else {
    const tokens = [
      ...assetsSection.lines.join("\n").matchAll(/`([^`]+)`/g),
    ].map((match) => match[1].trim());
    for (const asset of expectedAssets) {
      if (!tokens.includes(asset)) {
        errors.push(`RELEASE.md 构建产物 is missing \`${asset}\``);
      }
    }
    const extra = tokens.filter(
      (token) => /\.(exe|txt)$/i.test(token) && !expectedAssets.includes(token),
    );
    if (extra.length > 0) {
      errors.push(
        `RELEASE.md 构建产物 lists unexpected artifacts: ${[...new Set(extra)].join(", ")}`,
      );
    }
  }
  for (const match of notes.matchAll(
    /FlowDesk_[0-9A-Za-z.+-]+_x64-setup\.exe/g,
  )) {
    if (match[0] !== expectedInstaller) {
      errors.push(
        `RELEASE.md references installer ${match[0]}, expected ${expectedInstaller}`,
      );
    }
  }

  if (/^## \[/m.test(notes)) {
    errors.push(
      "RELEASE.md must be curated release notes, not raw CHANGELOG headings",
    );
  }
  if (/github\.com\/muutot\/keymouse_monitor/i.test(notes)) {
    errors.push(
      "RELEASE.md links to the legacy muutot/keymouse_monitor repository",
    );
  }

  const linkPattern = new RegExp(COMMIT_LINK_SOURCE, "g");
  const hashes = [];
  for (const match of notes.matchAll(linkPattern)) {
    if (match[1] !== match[2]) {
      errors.push(
        `RELEASE.md commit link text ${match[1]} does not match its URL hash ${match[2]}`,
      );
    }
    hashes.push(match[1]);
  }
  const stripped = notes.replace(new RegExp(COMMIT_LINK_SOURCE, "g"), "");
  if (/github\.com\/[^\s)]+\/commit\//i.test(stripped)) {
    errors.push(
      "RELEASE.md commit links must use the format [`8hex`](https://github.com/muutot/FlowDesk/commit/8hex)",
    );
  }
  if (hashes.length === 0) {
    errors.push("RELEASE.md must link at least one commit hash");
  }
  return errors;
}

/** Unique 8-char commit hashes linked in RELEASE.md. */
export function extractReleaseCommitHashes(text) {
  const notes = String(text ?? "").replace(/\r\n/g, "\n");
  const hashes = [];
  for (const match of notes.matchAll(new RegExp(COMMIT_LINK_SOURCE, "g"))) {
    if (!hashes.includes(match[1])) hashes.push(match[1]);
  }
  return hashes;
}

/**
 * Verify that every commit linked from RELEASE.md exists and is an ancestor of
 * the release commit. Callers supply Git-backed callbacks so this stays pure.
 */
export function commitLinkErrors(text, { resolveCommit, isAncestor }) {
  const errors = [];
  for (const hash of extractReleaseCommitHashes(text)) {
    let full = null;
    try {
      full = resolveCommit(hash);
    } catch {
      full = null;
    }
    if (!full) {
      errors.push(`RELEASE.md commit ${hash} does not exist`);
      continue;
    }
    if (!String(full).toLowerCase().startsWith(hash)) {
      errors.push(`RELEASE.md commit ${hash} is ambiguous`);
      continue;
    }
    let ancestor = false;
    try {
      ancestor = Boolean(isAncestor(full));
    } catch {
      ancestor = false;
    }
    if (!ancestor) {
      errors.push(
        `RELEASE.md commit ${hash} is not an ancestor of the release commit`,
      );
    }
  }
  return errors;
}

function readText(root, name) {
  return readFileSync(path.join(root, name), "utf8").replace(/\r\n/g, "\n");
}

/**
 * Validate every version anchor, the CHANGELOG release section and RELEASE.md
 * using a caller-provided file reader (filesystem or a tagged Git tree).
 */
export function checkReleaseContent(read, version) {
  const packageLock = JSON.parse(read("package-lock.json"));
  const cargoLock = read("Cargo.lock");
  const readme = read("README.md");
  const development = read("DEVELOPMENT.md");
  const appRc = read("static/icon/app.rc");

  const readmeExampleLine = readme
    .split("\n")
    .find((line) => line.includes("/api/version"));
  const readmeExampleVersion = readmeExampleLine?.match(
    /"version"\s*:\s*"([^"]+)"/,
  )?.[1];
  const readmeStructureVersion = readme.match(
    /[├└]──\s+version\s+#\s*(\S+)/,
  )?.[1];
  const developmentVersion = development.match(/版本号目前为\s*`([^`]+)`/)?.[1];
  const appRcVersion = appRc.match(/^FILEVERSION\s+(\S+)\s*$/m)?.[1];

  const expectedAppRcVersion = versionCsv(version);
  const entries = [
    ["package.json", JSON.parse(read("package.json")).version, version],
    ["package-lock.json", packageLock.version, version],
    [
      'package-lock.json packages[""].version',
      packageLock.packages?.[""]?.version,
      version,
    ],
    ["Cargo.toml", packageVersion(read("Cargo.toml"), "Cargo.toml"), version],
    [
      "src-tauri/Cargo.toml",
      packageVersion(read("src-tauri/Cargo.toml"), "src-tauri/Cargo.toml"),
      version,
    ],
    [
      "Cargo.lock flowdesk",
      lockfilePackageVersion(cargoLock, "flowdesk"),
      version,
    ],
    [
      "Cargo.lock flowdesk-desktop",
      lockfilePackageVersion(cargoLock, "flowdesk-desktop"),
      version,
    ],
    [
      "src-tauri/tauri.conf.json",
      JSON.parse(read("src-tauri/tauri.conf.json")).version,
      version,
    ],
    ["README.md /api/version example", readmeExampleVersion, version],
    ["README.md project structure", readmeStructureVersion, version],
    ["DEVELOPMENT.md version", developmentVersion, version],
    ["static/icon/app.rc FILEVERSION", appRcVersion, expectedAppRcVersion],
  ];

  const errors = entries
    .filter(([, actual, expected]) => actual !== expected)
    .map(([name, actual, expected]) =>
      actual === undefined
        ? `${name} is missing, expected ${expected}`
        : `${name} is ${actual}, expected ${expected}`,
    );

  const escapeRe = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const heading = escapeRe(`## [${version}]`);
  // Match until the next version heading or end of input. `(?![\s\S])` is the
  // true end-of-input assertion; JS treats `\z` as a literal `z`, and `$` is
  // line-anchored under /m.
  const releaseNotesPattern = new RegExp(
    `^${heading}\\s*\\n([\\s\\S]*?)(?=^## \\[|(?!\\s|[\\s\\S]))`,
    "m",
  );
  const changelog = read("CHANGELOG.md");
  const changelogNotes = changelog.match(releaseNotesPattern)?.[1] ?? "";
  if (!changelogNotes.trim()) {
    errors.push(`CHANGELOG.md has no non-empty [${version}] section`);
  }

  let releaseNotes = "";
  try {
    releaseNotes = read("RELEASE.md");
  } catch {
    errors.push("RELEASE.md is missing");
  }
  if (releaseNotes) {
    errors.push(...releaseNotesErrors(releaseNotes, version));
  }

  return errors;
}

export function checkRelease(root = DEFAULT_ROOT, { gitLinks = true } = {}) {
  const baseRoot = path.resolve(root);
  const read = (name) => readText(baseRoot, name);

  const version = read("version").trim();
  const errors = checkReleaseContent(read, version);

  let notes = "";
  try {
    notes = read("RELEASE.md").trim();
  } catch {
    notes = "";
  }

  // Verify RELEASE.md commit links against history when this is a full clone.
  // Shallow clones (default CI checkout) skip this; the release workflow's
  // resolve job checks them with fetch-depth: 0.
  if (gitLinks && notes && existsSync(path.join(baseRoot, ".git"))) {
    const git = (...args) =>
      execFileSync("git", ["-C", baseRoot, ...args], {
        encoding: "utf8",
        stdio: ["ignore", "pipe", "pipe"],
      }).trim();
    let shallow = true;
    try {
      shallow = git("rev-parse", "--is-shallow-repository") === "true";
    } catch {
      shallow = true;
    }
    if (!shallow) {
      errors.push(
        ...commitLinkErrors(notes, {
          resolveCommit: (hash) => {
            try {
              return git("rev-parse", "--verify", `${hash}^{commit}`);
            } catch {
              return null;
            }
          },
          isAncestor: (full) => {
            try {
              git("merge-base", "--is-ancestor", full, "HEAD");
              return true;
            } catch {
              return false;
            }
          },
        }),
      );
    }
  }

  return { version, notes, errors };
}

function parseArgs(argv) {
  let root = process.env.FLOWDESK_RELEASE_ROOT
    ? path.resolve(process.env.FLOWDESK_RELEASE_ROOT)
    : DEFAULT_ROOT;
  let notes = false;
  let notesFile = null;
  for (let index = 0; index < argv.length; index++) {
    const arg = argv[index];
    if (arg === "--notes") {
      notes = true;
    } else if (arg === "--notes-file") {
      notesFile = argv[++index];
      if (!notesFile) throw new Error("--notes-file requires a path");
    } else if (arg.startsWith("--")) {
      throw new Error(`Unknown option: ${arg}`);
    } else {
      root = path.resolve(arg);
    }
  }
  return { root, notes, notesFile };
}

export function main(argv = process.argv.slice(2)) {
  const { root, notes: wantNotes, notesFile } = parseArgs(argv);
  const { version, notes, errors } = checkRelease(root);
  if (errors.length > 0) {
    throw new Error(errors.join("\n"));
  }
  if (notesFile) {
    writeFileSync(
      path.resolve(notesFile),
      notes.endsWith("\n") ? notes : `${notes}\n`,
      "utf8",
    );
  }
  if (wantNotes) {
    process.stdout.write(notes);
  } else if (!notesFile) {
    console.log(
      `Release version ${version}: manifests, changelog and RELEASE.md consistent`,
    );
  } else {
    console.log(`Release version ${version}: wrote ${notesFile}`);
  }
}

if (
  process.argv[1] &&
  pathToFileURL(path.resolve(process.argv[1])).href === import.meta.url
) {
  try {
    main(process.argv.slice(2));
  } catch (error) {
    console.error(error instanceof Error ? error.message : String(error));
    process.exit(1);
  }
}
