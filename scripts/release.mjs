#!/usr/bin/env node
/**
 * release.mjs — Local-only release preparation for FlowDesk.
 *
 * Two-pass flow:
 *   1. Bump every version anchor, rename CHANGELOG's `## [Unreleased]` to the
 *      target version, and check RELEASE.md. If RELEASE.md is stale, print
 *      curation instructions and exit 0 without committing.
 *   2. After RELEASE.md is curated, re-run the same command: validate, commit
 *      only the release files as `chore(release): bump version to X.Y.Z`, and
 *      create the annotated tag vX.Y.Z.
 *
 * The script NEVER pushes. Push the branch first, then the tag, manually.
 *
 * Usage:
 *   node scripts/release.mjs <version|patch|minor|major> [--dry-run] [--skip-checks]
 */

import { execFileSync, execSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import process from "node:process";
import { pathToFileURL } from "node:url";

import {
  cargoLockRootVersion,
  replaceCargoLockRootVersions,
  ROOT_PACKAGES,
} from "./cargo-lock.mjs";
import {
  checkRelease,
  versionCsv,
} from "./check-release-version.mjs";

export const RELEASE_FILES = [
  "version",
  "package.json",
  "package-lock.json",
  "Cargo.toml",
  "Cargo.lock",
  "src-tauri/Cargo.toml",
  "src-tauri/tauri.conf.json",
  "static/icon/app.rc",
  "README.md",
  "DEVELOPMENT.md",
  "CHANGELOG.md",
  "RELEASE.md",
];
const RELEASE_FILE_SET = new Set(RELEASE_FILES);

export function parseSemver(version, label = "version") {
  const match = String(version ?? "")
    .trim()
    .match(/^v?(\d+)\.(\d+)\.(\d+)(-[0-9A-Za-z.-]+)?(\+[0-9A-Za-z.-]+)?$/);
  if (!match) throw new Error(`Invalid ${label}: ${version}`);
  return {
    major: Number(match[1]),
    minor: Number(match[2]),
    patch: Number(match[3]),
    pre: match[4] ?? "",
    build: match[5] ?? "",
  };
}

export function nextVersion(current, target) {
  const cur = parseSemver(current, "current version");
  const raw = String(target ?? "").trim();
  if (["major", "minor", "patch"].includes(raw)) {
    const next = { ...cur, pre: "", build: "" };
    if (raw === "major") {
      next.major += 1;
      next.minor = 0;
      next.patch = 0;
    } else if (raw === "minor") {
      next.minor += 1;
      next.patch = 0;
    } else {
      next.patch += 1;
    }
    return `${next.major}.${next.minor}.${next.patch}`;
  }
  const next = parseSemver(raw, "target version");
  const normalized = `${next.major}.${next.minor}.${next.patch}${next.pre}${next.build}`;
  const coreDiff =
    next.major - cur.major || next.minor - cur.minor || next.patch - cur.patch;
  if (coreDiff < 0) {
    throw new Error(`Refusing to downgrade from ${current} to ${normalized}`);
  }
  if (coreDiff === 0 && !cur.pre && next.pre) {
    throw new Error(`Refusing to downgrade from ${current} to ${normalized}`);
  }
  return normalized;
}

export function resolveBranchRefs(abbreviated) {
  const branch = String(abbreviated).startsWith("heads/")
    ? String(abbreviated).slice("heads/".length)
    : String(abbreviated);
  return { branch, ref: `refs/heads/${branch}` };
}

function editText(text, transform) {
  const crlf = text.includes("\r\n");
  const normalized = text.replace(/\r\n/g, "\n");
  const updated = transform(normalized);
  return crlf ? updated.replace(/\n/g, "\r\n") : updated;
}

/** Replace the version field inside one Cargo.toml `[package]` section. */
export function replacePackageVersion(source, version, name = "Cargo.toml") {
  const start = source.search(/^\[package\]\s*$/m);
  if (start < 0) throw new Error(`${name}: [package] section not found`);
  const rest = source.slice(start + 1);
  const nextSection = rest.search(/^\[/m);
  const end = nextSection >= 0 ? start + 1 + nextSection : source.length;
  const section = source.slice(start, end);
  const versionPattern = /^(\s*version\s*=\s*")[^"]+(")/m;
  if (!versionPattern.test(section)) {
    throw new Error(`${name}: [package] version field not found`);
  }
  const updated = section.replace(versionPattern, `$1${version}$2`);
  return source.slice(0, start) + updated + source.slice(end);
}

/** Edit a top-level JSON `"version"` string in place, preserving formatting. */
export function updateJsonVersion(text, currentVersion, version, label = "JSON") {
  const parsed = JSON.parse(text);
  if (parsed.version !== currentVersion) {
    throw new Error(
      `${label}: version is ${parsed.version ?? "missing"}, expected ${currentVersion}`,
    );
  }
  return editText(text, (normalized) => {
    const lines = normalized.split("\n");
    const index = lines.findIndex((line) => /^\s{2}"version"\s*:/.test(line));
    if (index < 0) {
      throw new Error(`${label}: top-level version field not found`);
    }
    lines[index] = lines[index].replace(
      /("version"\s*:\s*")[^"]+(")/,
      `$1${version}$2`,
    );
    const updated = lines.join("\n");
    if (JSON.parse(updated).version !== version) {
      throw new Error(`${label}: failed to update version`);
    }
    return updated;
  });
}

/** Edit package-lock.json's top-level and `packages[""]` version fields. */
export function updatePackageLockVersions(text, currentVersion, version) {
  const parsed = JSON.parse(text);
  if (
    parsed.version !== currentVersion ||
    parsed.packages?.[""]?.version !== currentVersion
  ) {
    throw new Error(
      `package-lock.json: root versions are ${parsed.version} / ${
        parsed.packages?.[""]?.version
      }, expected ${currentVersion}`,
    );
  }
  return editText(text, (normalized) => {
    const lines = normalized.split("\n");
    let topDone = false;
    let rootDone = false;
    for (let index = 0; index < lines.length; index++) {
      if (!topDone && /^  "version"\s*:/.test(lines[index])) {
        lines[index] = lines[index].replace(
          /("version"\s*:\s*")[^"]+(")/,
          `$1${version}$2`,
        );
        topDone = true;
        continue;
      }
      if (!rootDone && /^    "":\s*\{/.test(lines[index])) {
        for (let inner = index + 1; inner < lines.length; inner++) {
          if (/^      "version"\s*:/.test(lines[inner])) {
            lines[inner] = lines[inner].replace(
              /("version"\s*:\s*")[^"]+(")/,
              `$1${version}$2`,
            );
            rootDone = true;
            break;
          }
          if (/^    \}/.test(lines[inner])) break;
        }
      }
    }
    if (!topDone || !rootDone) {
      throw new Error("package-lock.json: root version fields not found");
    }
    const updated = lines.join("\n");
    const check = JSON.parse(updated);
    if (
      check.version !== version ||
      check.packages?.[""]?.version !== version
    ) {
      throw new Error("package-lock.json: failed to update root versions");
    }
    return updated;
  });
}

/** Rename CHANGELOG's `## [Unreleased]` heading to the release version. */
export function updateChangelogForRelease(text, currentVersion, version) {
  return editText(text, (normalized) => {
    if (currentVersion === version) return normalized;
    if (/^## \[Unreleased\][ \t]*$/m.test(normalized)) {
      return normalized.replace(
        /^## \[Unreleased\][ \t]*$/m,
        `## [${version}]`,
      );
    }
    if (
      new RegExp(
        `^## \\[${version.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\][ \\t]*$`,
        "m",
      ).test(normalized)
    ) {
      return normalized;
    }
    throw new Error(
      "CHANGELOG.md is missing a `## [Unreleased]` section; move unreleased entries under it before releasing",
    );
  });
}

export function updateReadmeVersions(text, version) {
  return editText(text, (normalized) => {
    let exampleFound = false;
    let structureFound = false;
    const lines = normalized.split("\n").map((line) => {
      let updated = line;
      if (updated.includes("/api/version")) {
        const versionField = /("version"\s*:\s*")[^"]+(")/;
        if (versionField.test(updated)) {
          exampleFound = true;
          updated = updated.replace(versionField, `$1${version}$2`);
        }
      }
      const structure = updated.match(/^([├└]──\s+version\s+#\s*)(\S+)(.*)$/);
      if (structure) {
        structureFound = true;
        updated = `${structure[1]}${version}${structure[3]}`;
      }
      return updated;
    });
    if (!exampleFound) throw new Error("README.md: /api/version example not found");
    if (!structureFound) {
      throw new Error("README.md: project structure version entry not found");
    }
    return lines.join("\n");
  });
}

export function updateDevelopmentVersion(text, version) {
  return editText(text, (normalized) => {
    if (!/版本号目前为\s*`[^`]+`/.test(normalized)) {
      throw new Error("DEVELOPMENT.md: version sentence not found");
    }
    return normalized.replace(
      /(版本号目前为\s*`)[^`]+(`)/,
      `$1${version}$2`,
    );
  });
}

export function updateAppRcVersion(text, version) {
  const csv = versionCsv(version);
  return editText(text, (normalized) => {
    let updated = normalized;
    for (const field of ["FILEVERSION", "PRODUCTVERSION"]) {
      const pattern = new RegExp(`^(${field}\\s+)\\S+\\s*$`, "m");
      if (!pattern.test(updated)) {
        throw new Error(`static/icon/app.rc: ${field} not found`);
      }
      updated = updated.replace(pattern, `$1${csv}`);
    }
    return updated;
  });
}

function printUsage() {
  console.log(
    "Usage: node scripts/release.mjs [--dry-run] [--skip-checks] <version|patch|minor|major>",
  );
}

function parseArgs(argv) {
  let dryRun = false;
  let skipChecks = false;
  let help = false;
  let target = null;
  for (const arg of argv) {
    if (arg === "--dry-run") dryRun = true;
    else if (arg === "--skip-checks") skipChecks = true;
    else if (arg === "--help" || arg === "-h") help = true;
    else if (arg.startsWith("--")) throw new Error(`Unknown option: ${arg}`);
    else if (target !== null) throw new Error(`Unexpected argument: ${arg}`);
    else target = arg;
  }
  return { dryRun, skipChecks, help, target };
}

export function main(argv = process.argv.slice(2)) {
  const fail = (message) => {
    console.error(`\n  ERROR: ${message}`);
    process.exit(1);
  };
  const ROOT = execFileSync("git", ["rev-parse", "--show-toplevel"], {
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
  }).trim();
  const git = (args, opts = {}) =>
    execFileSync("git", args, {
      cwd: ROOT,
      encoding: "utf8",
      stdio: ["ignore", "pipe", "pipe"],
      ...opts,
    }).trim();
  const read = (file) => readFileSync(path.join(ROOT, file), "utf8");
  const changedPaths = () => {
    const names = new Set();
    for (const args of [
      ["diff", "--name-only"],
      ["diff", "--cached", "--name-only"],
      ["ls-files", "--others", "--exclude-standard"],
    ]) {
      for (const line of git(args).split("\n")) {
        if (line.trim()) names.add(line.trim());
      }
    }
    return [...names];
  };

  let options;
  try {
    options = parseArgs(argv);
  } catch (error) {
    printUsage();
    fail(error.message);
  }
  if (options.help) {
    printUsage();
    return;
  }
  if (!options.target) {
    printUsage();
    fail("a version or bump keyword (patch/minor/major) is required");
  }

  const abbreviated = git(["rev-parse", "--abbrev-ref", "HEAD"]);
  if (abbreviated === "HEAD") {
    fail("refusing to release from a detached HEAD; check out a branch first");
  }
  const { branch, ref: branchRef } = resolveBranchRefs(abbreviated);

  const outside = changedPaths().filter((file) => !RELEASE_FILE_SET.has(file));
  if (outside.length > 0) {
    fail(
      "the working tree has changes outside the release files.\n" +
        "  The release commit only carries the release files, so commit or stash these first:\n" +
        outside.map((file) => `    ${file}`).join("\n"),
    );
  }

  const currentVersion = read("version").trim();
  let version;
  try {
    version = nextVersion(currentVersion, options.target);
  } catch (error) {
    fail(error.message);
  }
  const tag = `v${version}`;
  const expectedSubject = `chore(release): bump version to ${version}`;

  const analyzeRelease = () => {
    const errors = checkRelease(ROOT).errors;
    return {
      releaseErrors: errors.filter((error) => error.startsWith("RELEASE.md")),
      otherErrors: errors.filter((error) => !error.startsWith("RELEASE.md")),
    };
  };
  const printReleaseInstructions = (errors) => {
    console.log(`\nRELEASE.md needs update for ${tag}.`);
    for (const error of errors) console.log(`  - ${error}`);
    console.log(
      "  Curate RELEASE.md from CHANGELOG.md and `node scripts/changelog.mjs --from <old-tag> --to HEAD`",
    );
    console.log(
      "  using .agents/skills/flowdesk-release/release_template.md (details: docs/RELEASE.md),",
    );
    console.log(
      `  then re-run: node scripts/release.mjs ${version}`,
    );
  };

  // If the version is already bumped (Pass 2), check RELEASE.md before the
  // preflight gate: an uncurated RELEASE.md is the expected Pass 1 state, not
  // a test failure.
  if (currentVersion === version) {
    const { releaseErrors, otherErrors } = analyzeRelease();
    if (otherErrors.length > 0) fail(otherErrors.join("\n"));
    if (releaseErrors.length > 0) {
      printReleaseInstructions(releaseErrors);
      return;
    }
  }

  if (!options.skipChecks) {
    console.log("\n[1/6] Running preflight checks...");
    try {
      execSync("npm run check", { cwd: ROOT, stdio: "inherit" });
    } catch {
      fail("preflight `npm run check` failed");
    }
    try {
      execFileSync(
        "cargo",
        ["metadata", "--locked", "--format-version", "1"],
        { cwd: ROOT, stdio: ["ignore", "ignore", "inherit"] },
      );
    } catch {
      fail("preflight `cargo metadata --locked` failed (Cargo.lock is out of date or invalid)");
    }
    console.log("  ✓ preflight checks passed");
  }

  // [2/6] Bump every version anchor in memory first so a missing section
  // aborts before any file is written.
  console.log(
    `\n[2/6] Bumping version ${currentVersion} -> ${version} (${branch})...`,
  );
  const planned = new Map();
  const plan = (file, transform) => {
    const original = read(file);
    const updated = transform(original);
    if (updated !== original) planned.set(file, { original, updated });
  };
  try {
    plan("version", () => `${version}\n`);
    plan("package.json", (text) =>
      updateJsonVersion(text, currentVersion, version, "package.json"),
    );
    plan("package-lock.json", (text) =>
      updatePackageLockVersions(text, currentVersion, version),
    );
    plan("Cargo.toml", (text) =>
      editText(text, (normalized) =>
        replacePackageVersion(normalized, version, "Cargo.toml"),
      ),
    );
    plan("src-tauri/Cargo.toml", (text) =>
      editText(text, (normalized) =>
        replacePackageVersion(normalized, version, "src-tauri/Cargo.toml"),
      ),
    );
    plan("Cargo.lock", (text) => {
      for (const packageName of ROOT_PACKAGES) {
        const found = cargoLockRootVersion(text, packageName);
        if (found !== currentVersion) {
          throw new Error(
            `Cargo.lock: ${packageName} is ${found ?? "missing"}, expected ${currentVersion}`,
          );
        }
      }
      return replaceCargoLockRootVersions(text, version);
    });
    plan("src-tauri/tauri.conf.json", (text) =>
      updateJsonVersion(text, currentVersion, version, "src-tauri/tauri.conf.json"),
    );
    plan("README.md", (text) => updateReadmeVersions(text, version));
    plan("DEVELOPMENT.md", (text) => updateDevelopmentVersion(text, version));
    plan("static/icon/app.rc", (text) => updateAppRcVersion(text, version));
    plan("CHANGELOG.md", (text) =>
      updateChangelogForRelease(text, currentVersion, version),
    );
  } catch (error) {
    fail(error instanceof Error ? error.message : String(error));
  }
  for (const [file, { updated }] of planned) {
    writeFileSync(path.join(ROOT, file), updated, "utf8");
  }
  const restorePlanned = () => {
    for (const [file, { original }] of planned) {
      writeFileSync(path.join(ROOT, file), original, "utf8");
    }
  };
  if (planned.size === 0) console.log("  ✓ already at this version");
  else console.log(`  ✓ updated ${planned.size} release file(s)`);

  if (!options.skipChecks && planned.size > 0) {
    try {
      execFileSync(
        "cargo",
        ["metadata", "--locked", "--format-version", "1"],
        { cwd: ROOT, stdio: ["ignore", "ignore", "inherit"] },
      );
    } catch {
      restorePlanned();
      fail(
        "Cargo.lock is invalid after bumping root package versions (`cargo metadata --locked` failed); restored release files",
      );
    }
  }

  console.log("\n[3/6] Checking RELEASE.md and release anchors...");
  const { releaseErrors, otherErrors } = analyzeRelease();
  if (otherErrors.length > 0) {
    restorePlanned();
    fail(
      "release validation failed:\n" +
        otherErrors.map((error) => `  - ${error}`).join("\n"),
    );
  }
  if (releaseErrors.length > 0) {
    printReleaseInstructions(releaseErrors);
    return;
  }
  console.log(`  ✓ RELEASE.md and manifests match ${tag}`);

  if (options.dryRun) {
    console.log("\n[4/6] Commit (skipped in dry-run mode)");
    console.log("[5/6] Tag (skipped in dry-run mode)");
    console.log("[6/6] Push (skipped; this script never pushes)");
    console.log(
      `\nDry run complete for ${tag}. Version files were updated; nothing was committed or tagged.`,
    );
    return;
  }

  console.log("\n[4/6] Committing...");
  const changedReleaseFiles = changedPaths().filter((file) =>
    RELEASE_FILE_SET.has(file),
  );
  if (changedReleaseFiles.length > 0) {
    git(["add", "--", ...changedReleaseFiles]);
    const staged = git(["diff", "--cached", "--name-only"])
      .split("\n")
      .filter(Boolean);
    const stray = staged.filter((file) => !RELEASE_FILE_SET.has(file));
    if (stray.length > 0) {
      fail(
        `refusing to commit non-release files: ${stray.join(", ")}\n  Unstage them and re-run the release script.`,
      );
    }
    git(["commit", "-m", expectedSubject]);
    console.log(`  ✓ committed ${staged.length} file(s): ${expectedSubject}`);
  } else {
    const headSubject = git(["log", "-1", "--pretty=%s"]);
    if (headSubject !== expectedSubject) {
      fail(
        `nothing to commit and HEAD is "${headSubject}", not the release commit "${expectedSubject}"`,
      );
    }
    console.log(`  ✓ HEAD is already the release commit: ${expectedSubject}`);
  }

  console.log("\n[5/6] Tagging...");
  const headSubject = git(["log", "-1", "--pretty=%s"]);
  if (headSubject !== expectedSubject) {
    fail(
      `refusing to tag ${tag}: HEAD is "${headSubject}", expected "${expectedSubject}"`,
    );
  }
  let existingTag = "";
  try {
    existingTag = git(["rev-parse", "-q", "--verify", `refs/tags/${tag}^{}`]);
  } catch {
    existingTag = "";
  }
  if (existingTag) {
    const headCommit = git(["rev-parse", "HEAD"]);
    if (existingTag !== headCommit) {
      fail(
        `${tag} already exists but points at ${existingTag}, not the current release commit ${headCommit}.\n` +
          `  Delete the stale tag (git tag -d ${tag}) and re-run, or keep the existing release as-is.`,
      );
    }
    console.log(`  ✓ ${tag} already exists and points at the release commit`);
  } else {
    git(["tag", "-a", tag, "-m", `Release ${tag}`]);
    console.log(`  ✓ created annotated tag ${tag}`);
  }

  console.log("\n[6/6] Push (skipped; this script never pushes)");
  console.log("  The release commit and tag exist only locally. Push them manually:");
  console.log(`    git push origin ${branchRef}`);
  console.log(`    git push origin refs/tags/${tag}`);
  console.log("  Push the branch first, the tag last (the tag triggers the release workflow).");
  console.log(`\n✓ Release ${version} prepared locally. Tag: ${tag}`);
}

if (
  process.argv[1] &&
  pathToFileURL(path.resolve(process.argv[1])).href === import.meta.url
) {
  try {
    main(process.argv.slice(2));
  } catch (error) {
    console.error(`\n  ERROR: ${error instanceof Error ? error.message : String(error)}`);
    process.exit(1);
  }
}
