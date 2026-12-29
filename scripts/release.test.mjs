import { afterEach, describe, expect, it } from "vitest";
import { execFileSync, spawnSync } from "node:child_process";
import {
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import {
  nextVersion,
  RELEASE_FILES,
  replacePackageVersion,
  resolveBranchRefs,
  updateAppRcVersion,
  updateChangelogForRelease,
  updateDevelopmentVersion,
  updateJsonVersion,
  updatePackageLockVersions,
  updateReadmeVersions,
} from "./release.mjs";
import {
  fixtureFiles,
  releaseNotes,
  writeFixtureFiles,
} from "./release-fixture.mjs";

const script = fileURLToPath(new URL("./release.mjs", import.meta.url));
const tempRoots = [];

function tempRoot() {
  const dir = mkdtempSync(path.join(os.tmpdir(), "flowdesk-release-script-"));
  tempRoots.push(dir);
  return dir;
}

function createRepo() {
  const root = tempRoot();
  const git = (...args) =>
    execFileSync("git", args, {
      cwd: root,
      encoding: "utf8",
      stdio: ["ignore", "pipe", "pipe"],
    }).trim();
  git("init", "-q", "-b", "main");
  git("config", "user.name", "Release Fixture");
  git("config", "user.email", "fixture@example.invalid");
  git("config", "commit.gpgsign", "false");
  git("config", "core.hooksPath", ".unused-hooks");
  writeFileSync(path.join(root, "README.txt"), "fixture\n");
  git("add", "README.txt");
  git("commit", "-qm", "chore: initial fixture");
  const base = git("rev-parse", "HEAD");
  const files = {
    ...fixtureFiles("3.8.0", { commitHash: base.slice(0, 8) }),
    "CHANGELOG.md": [
      "## [Unreleased]",
      "",
      "- (test) pending fixture change",
      "",
      "## [3.8.0]",
      "",
      "- old fixture note",
      "",
    ].join("\n"),
  };
  writeFixtureFiles(root, files);
  git("add", ".");
  git("commit", "-qm", "chore: release fixture baseline");
  const baseline = git("rev-parse", "HEAD");
  const run = (args = []) =>
    spawnSync(process.execPath, [script, ...args], {
      cwd: root,
      encoding: "utf8",
    });
  return { root, git, base, baseline, run };
}

afterEach(() => {
  for (const dir of tempRoots.splice(0)) {
    rmSync(dir, { recursive: true, force: true });
  }
});

describe("release helpers", () => {
  it("computes semantic and explicit target versions", () => {
    expect(nextVersion("3.8.0", "patch")).toBe("3.8.1");
    expect(nextVersion("3.8.0", "minor")).toBe("3.9.0");
    expect(nextVersion("3.8.0", "major")).toBe("4.0.0");
    expect(nextVersion("3.8.0", "v3.9.0")).toBe("3.9.0");
    expect(nextVersion("3.8.0-rc.1", "3.8.0")).toBe("3.8.0");
    expect(nextVersion("3.8.0", "3.8.0")).toBe("3.8.0");
    expect(() => nextVersion("3.8.0", "3.7.9")).toThrow("Refusing to downgrade");
    expect(() => nextVersion("3.8.0", "3.8.0-beta.1")).toThrow(
      "Refusing to downgrade",
    );
    expect(() => nextVersion("3.8.0", "not-a-version")).toThrow(
      "Invalid target version",
    );
  });

  it("replaces only the [package] version in Cargo.toml", () => {
    const manifest = [
      "[workspace]",
      'members = ["src-tauri"]',
      "",
      "[package]",
      'name = "flowdesk"',
      'version = "3.8.0"',
      "",
      "[dependencies]",
      'serde = { version = "1.0.0" }',
      "",
    ].join("\n");
    const updated = replacePackageVersion(manifest, "3.9.0", "Cargo.toml");
    expect(updated).toContain('[package]\nname = "flowdesk"\nversion = "3.9.0"');
    expect(updated).toContain('serde = { version = "1.0.0" }');
    expect(() => replacePackageVersion("[dependencies]\n", "3.9.0")).toThrow(
      "[package] section not found",
    );
  });

  it("edits JSON versions in place without reformatting inline arrays", () => {
    const tauri = [
      "{",
      '  "productName": "FlowDesk",',
      '  "version": "3.8.0",',
      '  "bundle": {',
      '    "targets": ["nsis"]',
      "  }",
      "}",
      "",
    ].join("\n");
    const updated = updateJsonVersion(tauri, "3.8.0", "3.9.0", "tauri.conf.json");
    expect(updated).toBe(tauri.replace('"version": "3.8.0"', '"version": "3.9.0"'));
    expect(updated).toContain('"targets": ["nsis"]');
    expect(() => updateJsonVersion(tauri, "3.7.0", "3.9.0")).toThrow(
      "expected 3.7.0",
    );
  });

  it("edits both package-lock root versions and leaves dependencies alone", () => {
    const lock = JSON.stringify(
      {
        name: "flowdesk",
        version: "3.8.0",
        lockfileVersion: 3,
        packages: {
          "": { name: "flowdesk", version: "3.8.0" },
          "node_modules/x": { version: "1.0.0" },
        },
      },
      null,
      2,
    ) + "\n";
    const updated = updatePackageLockVersions(lock, "3.8.0", "3.9.0");
    const parsed = JSON.parse(updated);
    expect(parsed.version).toBe("3.9.0");
    expect(parsed.packages[""].version).toBe("3.9.0");
    expect(parsed.packages["node_modules/x"].version).toBe("1.0.0");
    expect(updated).toContain('"version": "3.9.0"');
  });

  it("renames the Unreleased changelog heading idempotently", () => {
    const changelog = `## [Unreleased]\n\n- pending\n\n## [3.8.0]\n\n- old\n`;
    expect(updateChangelogForRelease(changelog, "3.8.0", "3.9.0")).toBe(
      `## [3.9.0]\n\n- pending\n\n## [3.8.0]\n\n- old\n`,
    );
    expect(updateChangelogForRelease(changelog, "3.8.0", "3.8.0")).toBe(changelog);
    expect(
      updateChangelogForRelease("## [3.9.0]\n\n- x\n", "3.8.0", "3.9.0"),
    ).toBe("## [3.9.0]\n\n- x\n");
    expect(() =>
      updateChangelogForRelease("## [3.8.0]\n\n- x\n", "3.8.0", "3.9.0"),
    ).toThrow("missing a `## [Unreleased]` section");
  });

  it("updates README, DEVELOPMENT and app.rc anchors", () => {
    const readme = fixtureFiles("3.8.0")["README.md"];
    const updatedReadme = updateReadmeVersions(readme, "3.9.0");
    expect(updatedReadme).toContain('{"version": "3.9.0", "name": "flowdesk"}');
    expect(updatedReadme).toContain("└── version                   # 3.9.0");

    const development = fixtureFiles("3.8.0")["DEVELOPMENT.md"];
    expect(updateDevelopmentVersion(development, "3.9.0")).toContain(
      "版本号目前为 `3.9.0`",
    );

    const appRc = fixtureFiles("3.8.0")["static/icon/app.rc"];
    const updatedRc = updateAppRcVersion(appRc, "3.9.0");
    expect(updatedRc).toContain("FILEVERSION 3,9,0,0");
    expect(updatedRc).toContain("PRODUCTVERSION 3,9,0,0");
  });

  it("resolves a branch whose name matches the release tag", () => {
    expect(resolveBranchRefs("main")).toEqual({
      branch: "main",
      ref: "refs/heads/main",
    });
    expect(resolveBranchRefs("heads/v3.9.0")).toEqual({
      branch: "v3.9.0",
      ref: "refs/heads/v3.9.0",
    });
  });
});

describe("release script CLI", () => {
  it("pass 1 bumps anchors and exits for RELEASE.md curation, then pass 2 commits and tags", () => {
    const { root, git, baseline, run } = createRepo();
    const first = run(["--skip-checks", "minor"]);
    expect(first.status, first.stdout + first.stderr).toBe(0);
    expect(first.stdout).toContain("RELEASE.md needs update for v3.9.0");
    expect(readFileSync(path.join(root, "version"), "utf8").trim()).toBe("3.9.0");
    expect(readFileSync(path.join(root, "CHANGELOG.md"), "utf8")).toContain(
      "## [3.9.0]",
    );
    expect(git("rev-parse", "HEAD")).toBe(baseline);
    expect(git("tag", "-l", "v3.9.0")).toBe("");

    writeFileSync(
      path.join(root, "RELEASE.md"),
      releaseNotes("3.9.0", baseline.slice(0, 8)),
    );
    const second = run(["--skip-checks", "3.9.0"]);
    expect(second.status, second.stdout + second.stderr).toBe(0);
    expect(second.stdout).toContain("git push origin refs/heads/main");
    expect(second.stdout).toContain("git push origin refs/tags/v3.9.0");
    expect(git("log", "-1", "--pretty=%s")).toBe(
      "chore(release): bump version to 3.9.0",
    );
    expect(git("rev-parse", "v3.9.0^{}")).toBe(git("rev-parse", "HEAD"));
    const changed = git("diff-tree", "--no-commit-id", "--name-only", "-r", "HEAD")
      .split("\n")
      .filter(Boolean)
      .sort();
    expect(changed).toEqual([...RELEASE_FILES].sort());
    expect(git("status", "--porcelain")).toBe("");

    const third = run(["--skip-checks", "3.9.0"]);
    expect(third.status, third.stdout + third.stderr).toBe(0);
    expect(third.stdout).toContain("HEAD is already the release commit");
    expect(third.stdout).toContain("already exists and points at the release commit");
  }, 60000);

  it("refuses to run with changes outside the release files", () => {
    const { root, run } = createRepo();
    writeFileSync(path.join(root, "unrelated.txt"), "work in progress\n");
    const result = run(["--skip-checks", "patch"]);
    expect(result.status).toBe(1);
    expect(result.stderr).toContain("changes outside the release files");
    expect(result.stderr).toContain("unrelated.txt");
    expect(readFileSync(path.join(root, "version"), "utf8").trim()).toBe("3.8.0");
  }, 30000);

  it("aborts before writing when CHANGELOG has no Unreleased section", () => {
    const { root, git, run } = createRepo();
    const changelog = path.join(root, "CHANGELOG.md");
    writeFileSync(changelog, `## [3.8.0]\n\n- old\n`);
    git("add", "CHANGELOG.md");
    git("commit", "-qm", "docs: drop unreleased heading");
    const result = run(["--skip-checks", "patch"]);
    expect(result.status).toBe(1);
    expect(result.stderr).toContain("missing a `## [Unreleased]` section");
    expect(readFileSync(path.join(root, "version"), "utf8").trim()).toBe("3.8.0");
  }, 30000);

  it("dry-run updates release files without committing or tagging", () => {
    const { root, git, baseline, run } = createRepo();
    writeFileSync(
      path.join(root, "RELEASE.md"),
      releaseNotes("3.9.0", baseline.slice(0, 8)),
    );
    const result = run(["--dry-run", "--skip-checks", "minor"]);
    expect(result.status, result.stdout + result.stderr).toBe(0);
    expect(result.stdout).toContain("skipped in dry-run mode");
    expect(readFileSync(path.join(root, "version"), "utf8").trim()).toBe("3.9.0");
    expect(git("rev-parse", "HEAD")).toBe(baseline);
    expect(git("tag", "-l", "v3.9.0")).toBe("");
  }, 30000);

  it("refuses to reuse a stale tag that points at another commit", () => {
    const { root, git, baseline, run } = createRepo();
    expect(run(["--skip-checks", "minor"]).status).toBe(0);
    git("tag", "-a", "v3.9.0", "-m", "stale tag");
    writeFileSync(
      path.join(root, "RELEASE.md"),
      releaseNotes("3.9.0", baseline.slice(0, 8)),
    );
    const result = run(["--skip-checks", "3.9.0"]);
    expect(result.status).toBe(1);
    expect(result.stderr).toContain("already exists but points at");
  }, 30000);
});
