import { afterEach, describe, expect, it } from "vitest";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import {
  checkRelease,
  commitLinkErrors,
  lockfilePackageVersion,
  packageVersion,
  releaseNotesErrors,
  versionCsv,
} from "./check-release-version.mjs";
import {
  fixtureFiles,
  releaseNotes,
  writeFixtureFiles,
} from "./release-fixture.mjs";

const script = fileURLToPath(
  new URL("./check-release-version.mjs", import.meta.url),
);
const repoRoot = path.resolve(path.dirname(script), "..");
const VERSION = readFileSync(path.join(repoRoot, "version"), "utf8").trim();
const tempRoots = [];

function tempRoot() {
  const dir = mkdtempSync(path.join(os.tmpdir(), "flowdesk-release-version-"));
  tempRoots.push(dir);
  return dir;
}

function writeFixture(root, overrides = {}) {
  writeFixtureFiles(root, { ...fixtureFiles(VERSION), ...overrides });
}

function runGuard(root, ...args) {
  return spawnSync(process.execPath, [script, root, ...args], {
    encoding: "utf8",
  });
}

afterEach(() => {
  for (const dir of tempRoots.splice(0)) {
    rmSync(dir, { recursive: true, force: true });
  }
});

describe("package and lockfile version parsing", () => {
  it("reads only the Cargo.toml [package] section", () => {
    expect(
      packageVersion(
        '[package]\nname = "flowdesk"\nversion = "1.2.3"\n\n[lib]\nversion = "9.9.9"\n',
        "Cargo.toml",
      ),
    ).toBe("1.2.3");
    expect(() =>
      packageVersion(
        '[package]\nname = "flowdesk"\n\n[lib]\nversion = "9.9.9"\n',
        "Cargo.toml",
      ),
    ).toThrow("[package] version field not found");
  });

  it("reads the flowdesk packages from Cargo.lock", () => {
    const lock = fixtureFiles(VERSION)["Cargo.lock"];
    expect(lockfilePackageVersion(lock, "flowdesk")).toBe(VERSION);
    expect(lockfilePackageVersion(lock, "flowdesk-desktop")).toBe(VERSION);
  });

  it("pads app.rc versions to four comma-separated fields", () => {
    expect(versionCsv("3.7.0")).toBe("3,7,0,0");
    expect(versionCsv("3.9.0-beta.1")).toBe("3,9,0,0");
    expect(versionCsv("1.2.3-beta.1")).toBe("1,2,3,0");
  });

  it("build script version CSV matches the release guard", () => {
    const bin = path.join(
      tempRoot(),
      process.platform === "win32"
        ? "version_csv_test.exe"
        : "version_csv_test",
    );
    const compile = spawnSync(
      "rustc",
      [
        "--edition=2021",
        "--test",
        path.join(repoRoot, "scripts", "version_csv.rs"),
        "-o",
        bin,
      ],
      { encoding: "utf8" },
    );
    expect(compile.status, compile.stderr).toBe(0);
    const run = spawnSync(bin, [], { encoding: "utf8" });
    expect(run.status, run.stderr).toBe(0);
    expect(run.stdout).toContain("strips_prerelease_and_build_suffixes");
    expect(run.stdout).toContain("2 passed");
  }, 30000);
});

describe("repository release version", () => {
  it("passes for the current repository", () => {
    const result = checkRelease(repoRoot);
    expect(result.version).toBe(VERSION);
    expect(result.errors).toEqual([]);
    expect(result.notes.startsWith(`# FlowDesk v${VERSION}`)).toBe(true);

    const run = spawnSync(process.execPath, [script], {
      cwd: repoRoot,
      encoding: "utf8",
    });
    expect(run.status).toBe(0);
    expect(run.stdout).toContain(`Release version ${VERSION}`);
  }, 30000);

  it("passes on a complete fixture and supports --notes and --notes-file", () => {
    const root = tempRoot();
    writeFixture(root);
    const result = checkRelease(root);
    expect(result.errors).toEqual([]);
    expect(result.notes).toBe(fixtureFiles(VERSION)["RELEASE.md"].trim());

    const run = runGuard(root);
    expect(run.status).toBe(0);
    expect(run.stdout).toContain(`Release version ${VERSION}`);

    const notesRun = runGuard(root, "--notes");
    expect(notesRun.status).toBe(0);
    expect(notesRun.stdout).toBe(fixtureFiles(VERSION)["RELEASE.md"].trim());

    const out = path.join(root, "release_notes.md");
    const fileRun = runGuard(root, "--notes-file", out);
    expect(fileRun.status).toBe(0);
    expect(readFileSync(out, "utf8")).toBe(fixtureFiles(VERSION)["RELEASE.md"]);
  });

  it("fails when Cargo.lock versions drift", () => {
    const lock = fixtureFiles(VERSION)["Cargo.lock"];

    const rootA = tempRoot();
    writeFixture(rootA, {
      "Cargo.lock": lock.replace(
        `name = "flowdesk"\nversion = "${VERSION}"`,
        'name = "flowdesk"\nversion = "3.6.0"',
      ),
    });
    const runA = runGuard(rootA);
    expect(runA.status).toBe(1);
    expect(runA.stderr).toContain("Cargo.lock flowdesk");

    const rootB = tempRoot();
    writeFixture(rootB, {
      "Cargo.lock": lock.replace(
        `name = "flowdesk-desktop"\nversion = "${VERSION}"`,
        'name = "flowdesk-desktop"\nversion = "3.6.0"',
      ),
    });
    const runB = runGuard(rootB);
    expect(runB.status).toBe(1);
    expect(runB.stderr).toContain("Cargo.lock flowdesk-desktop");
  });

  it("fails when the package-lock root package version drifts", () => {
    const lock = JSON.parse(fixtureFiles(VERSION)["package-lock.json"]);
    lock.packages[""].version = "3.6.0";
    const root = tempRoot();
    writeFixture(root, {
      "package-lock.json": `${JSON.stringify(lock, null, 2)}\n`,
    });
    const run = runGuard(root);
    expect(run.status).toBe(1);
    expect(run.stderr).toContain('packages[""].version');
  });

  it("fails when the README example version drifts", () => {
    const root = tempRoot();
    writeFixture(root, {
      "README.md": fixtureFiles(VERSION)["README.md"].replace(
        `"version": "${VERSION}"`,
        '"version": "3.6.0"',
      ),
    });
    const run = runGuard(root);
    expect(run.status).toBe(1);
    expect(run.stderr).toContain("README.md /api/version example");
  });

  it("fails when the README structure version drifts", () => {
    const root = tempRoot();
    writeFixture(root, {
      "README.md": fixtureFiles(VERSION)["README.md"].replace(
        `# ${VERSION}`,
        "# 3.6.0",
      ),
    });
    const run = runGuard(root);
    expect(run.status).toBe(1);
    expect(run.stderr).toContain("README.md project structure");
  });

  it("fails when the DEVELOPMENT.md version drifts", () => {
    const root = tempRoot();
    writeFixture(root, {
      "DEVELOPMENT.md": fixtureFiles(VERSION)["DEVELOPMENT.md"].replace(
        `版本号目前为 \`${VERSION}\``,
        "版本号目前为 `3.6.0`",
      ),
    });
    const run = runGuard(root);
    expect(run.status).toBe(1);
    expect(run.stderr).toContain("DEVELOPMENT.md version");
  });

  it("fails when app.rc FILEVERSION drifts", () => {
    const root = tempRoot();
    writeFixture(root, {
      "static/icon/app.rc": fixtureFiles(VERSION)["static/icon/app.rc"].replace(
        `FILEVERSION ${versionCsv(VERSION)}`,
        "FILEVERSION 3,6,0,0",
      ),
    });
    const run = runGuard(root);
    expect(run.status).toBe(1);
    expect(run.stderr).toContain("static/icon/app.rc FILEVERSION");
  });
});

describe("RELEASE.md guard", () => {
  it("accepts the fixture notes", () => {
    expect(releaseNotesErrors(releaseNotes(VERSION), VERSION)).toEqual([]);
  });

  it("rejects a stale title, bad date, missing sections and stale assets", () => {
    const notes = releaseNotes(VERSION);
    expect(
      releaseNotesErrors(
        notes.replace(`# FlowDesk v${VERSION}`, "# FlowDesk v0.0.1"),
        VERSION,
      ),
    ).toContain(`RELEASE.md title must be "# FlowDesk v${VERSION}"`);

    expect(
      releaseNotesErrors(
        notes.replace("> Released: 2026-12-29", "> Released: 2026-02-30"),
        VERSION,
      ),
    ).toContain(
      "RELEASE.md Released date 2026-02-30 is not a valid calendar date",
    );

    expect(
      releaseNotesErrors(
        notes.replace(/^- \*\*测试条目\*\*.*\n/m, ""),
        VERSION,
      ).join("\n"),
    ).toContain('section "## 主要变化" is empty');

    expect(
      releaseNotesErrors(
        notes.replace(/^- \*\*主程序\*\*.*\n/m, ""),
        VERSION,
      ).join("\n"),
    ).toContain("missing `flowdesk-desktop.exe`");

    const stale = notes.replace(
      `FlowDesk_${VERSION}_x64-setup.exe`,
      "FlowDesk_3.7.0_x64-setup.exe",
    );
    const staleErrors = releaseNotesErrors(stale, VERSION).join("\n");
    expect(staleErrors).toContain(
      `missing \`FlowDesk_${VERSION}_x64-setup.exe\``,
    );
    expect(staleErrors).toContain("unexpected artifacts");
    expect(staleErrors).toContain(
      "references installer FlowDesk_3.7.0_x64-setup.exe",
    );
  });

  it("rejects raw changelog headings, legacy links and malformed commit links", () => {
    const notes = releaseNotes(VERSION);
    expect(
      releaseNotesErrors(`## [${VERSION}]\n\n- raw\n`, VERSION).join("\n"),
    ).toContain("raw CHANGELOG headings");
    expect(
      releaseNotesErrors(
        notes.replace(
          "https://github.com/muutot/FlowDesk/commit/01234567",
          "https://github.com/muutot/keymouse_monitor/commit/01234567",
        ),
        VERSION,
      ).join("\n"),
    ).toContain("legacy muutot/keymouse_monitor");
    expect(
      releaseNotesErrors(
        notes.replace("commit/01234567", "commit/0123456"),
        VERSION,
      ).join("\n"),
    ).toContain("must link at least one commit hash");
    expect(
      releaseNotesErrors(
        notes.replace("| [`01234567`]", "| [`89abcdef`]"),
        VERSION,
      ).join("\n"),
    ).toContain("does not match its URL hash");
  });

  it("fails the CLI when RELEASE.md is stale", () => {
    const root = tempRoot();
    writeFixture(root, {
      "RELEASE.md": releaseNotes("3.7.0"),
    });
    const run = runGuard(root);
    expect(run.status).toBe(1);
    expect(run.stderr).toContain(`# FlowDesk v${VERSION}`);
  });

  it("validates commit links with caller-supplied Git lookups", () => {
    const notes = releaseNotes(VERSION, "01234567");
    const good = {
      resolveCommit: (hash) => (hash === "01234567" ? "01234567abcdef" : null),
      isAncestor: () => true,
    };
    expect(commitLinkErrors(notes, good)).toEqual([]);

    const missing = commitLinkErrors(notes, {
      resolveCommit: () => null,
      isAncestor: () => true,
    });
    expect(missing.join("\n")).toContain("does not exist");

    const unreachable = commitLinkErrors(notes, {
      resolveCommit: () => "01234567abcdef",
      isAncestor: () => false,
    });
    expect(unreachable.join("\n")).toContain("is not an ancestor");
  });
});
