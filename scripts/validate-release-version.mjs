// Resolve and validate the exact release tag before verification/building.
// --resolve inspects the tagged Git tree and exports its immutable identity;
// normal mode also requires the checked-out HEAD to equal the resolved tag.
import { execFileSync } from "node:child_process";
import { appendFileSync } from "node:fs";

import {
  checkReleaseContent,
  commitLinkErrors,
} from "./check-release-version.mjs";
import { normalizeCargoLockRootVersions } from "./cargo-lock.mjs";

const git = (...args) =>
  execFileSync("git", args, {
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
  }).trim();

const gitRaw = (...args) =>
  execFileSync("git", args, {
    encoding: "utf8",
    maxBuffer: 64 * 1024 * 1024,
    stdio: ["ignore", "pipe", "pipe"],
  });

const resolving = process.argv.includes("--resolve");
const env = process.env;
const failures = [];

const dispatch =
  env.GITHUB_EVENT_NAME === "workflow_dispatch" ||
  (!env.GITHUB_EVENT_NAME && env.GITHUB_REF_TYPE === "branch");
const input = dispatch
  ? env.GITHUB_EVENT_INPUTS_VERSION
  : env.GITHUB_REF_TYPE === "tag"
    ? env.GITHUB_REF_NAME
    : undefined;
if (
  !input ||
  !/^v?\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$/.test(input)
) {
  console.error(
    "Release identity requires a version or tag in the form [v]x.y.z[-prerelease]",
  );
  process.exit(1);
}
const version = input.replace(/^v/, "");
const tag = `v${version}`;
const prerelease = version.includes("-") ? "true" : "false";

let sha;
try {
  sha = git("rev-parse", "--verify", `refs/tags/${tag}^{commit}`);
} catch {
  console.error(`Release tag ${tag} does not resolve to an existing commit`);
  process.exit(1);
}

if (!dispatch && env.GITHUB_SHA) {
  try {
    if (git("rev-parse", "--verify", `${env.GITHUB_SHA}^{commit}`) !== sha) {
      failures.push("release tag moved after the triggering push");
    }
  } catch {
    failures.push("could not resolve the triggering push commit");
  }
}
if (!resolving && git("rev-parse", "HEAD") !== sha) {
  failures.push("checked-out HEAD does not equal the requested release tag");
}
if (env.RELEASE_SHA && env.RELEASE_SHA !== sha) {
  failures.push("release tag no longer equals the resolved release SHA");
}
if (env.RELEASE_TAG && env.RELEASE_TAG !== tag) {
  failures.push("release tag does not equal the resolved release tag");
}

const readAt = (ref) => (file) =>
  gitRaw("show", `${ref}:${file}`).replace(/\r\n/g, "\n");

let taggedVersion = "";
try {
  taggedVersion = readAt(sha)("version").trim();
} catch {
  failures.push("could not read version from the tagged tree");
}
if (taggedVersion && taggedVersion !== version) {
  failures.push(`version: ${taggedVersion} does not match ${tag}`);
}

try {
  failures.push(...checkReleaseContent(readAt(sha), version));
} catch (error) {
  failures.push(
    `could not validate release files at ${tag}: ${
      error instanceof Error ? error.message : String(error)
    }`,
  );
}

try {
  const notes = readAt(sha)("RELEASE.md");
  failures.push(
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
          git("merge-base", "--is-ancestor", full, sha);
          return true;
        } catch {
          return false;
        }
      },
    }),
  );
} catch {
  // Missing RELEASE.md is already reported by checkReleaseContent.
}

// The release may bump only the workspace root packages' versions in
// Cargo.lock; dependency drift belongs in its own verified commit, not in the
// tagged release tree.
try {
  const lock = readAt(sha)("Cargo.lock");
  const parent = git("rev-list", "--parents", "-n", "1", sha).split(" ")[1];
  if (parent) {
    try {
      const parentLock = readAt(parent)("Cargo.lock");
      if (
        normalizeCargoLockRootVersions(parentLock) !==
        normalizeCargoLockRootVersions(lock)
      ) {
        failures.push(
          "Cargo.lock changed beyond the root package versions",
        );
      }
    } catch {
      // Parent has no Cargo.lock (initial release); nothing to compare.
    }
  }
} catch {
  failures.push("could not parse Cargo.lock");
}

// Dispatch and push must satisfy the same release-commit rules.
const subject = git("log", "-1", "--pretty=%s", sha);
if (subject !== `chore(release): bump version to ${version}`) {
  failures.push("tag does not point at the release commit with the expected subject");
}

const releaseFiles = new Set([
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
]);
const headFiles = git(
  "diff-tree",
  "--root",
  "--no-commit-id",
  "--name-only",
  "-r",
  sha,
)
  .split("\n")
  .filter(Boolean);
const unexpected = headFiles.filter((file) => !releaseFiles.has(file));
if (unexpected.length > 0) {
  failures.push(
    `release commit touches non-release files: ${unexpected.join(", ")}`,
  );
}
if (git("rev-list", "--parents", "-n", "1", sha).split(" ").length > 2) {
  failures.push("release commit must not be a merge commit");
}

if (failures.length > 0) {
  console.error("Release identity validation failed:");
  for (const failure of failures) console.error(`  - ${failure}`);
  process.exit(1);
}
if (resolving && env.GITHUB_OUTPUT) {
  appendFileSync(
    env.GITHUB_OUTPUT,
    `release_tag=${tag}\nrelease_sha=${sha}\nversion=${version}\nprerelease=${prerelease}\n`,
  );
}
console.log(`Release identity ok: ${tag} (${sha})`);
