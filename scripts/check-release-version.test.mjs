import { afterEach, describe, expect, it } from "vitest";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import {
  checkRelease,
  lockfilePackageVersion,
  packageVersion,
  versionCsv,
} from "./check-release-version.mjs";

const script = fileURLToPath(
  new URL("./check-release-version.mjs", import.meta.url),
);
const repoRoot = path.resolve(path.dirname(script), "..");
const VERSION = "3.8.0";
const tempRoots = [];

function tempRoot() {
  const dir = mkdtempSync(path.join(os.tmpdir(), "flowdesk-release-version-"));
  tempRoots.push(dir);
  return dir;
}

function writeFiles(root, files) {
  for (const [name, content] of Object.entries(files)) {
    const target = path.join(root, name);
    mkdirSync(path.dirname(target), { recursive: true });
    writeFileSync(target, content);
  }
}

function fixtureFiles(version = VERSION) {
  const csv = versionCsv(version);
  return {
    version: `${version}\n`,
    "package.json": `${JSON.stringify(
      { name: "flowdesk", version, private: true },
      null,
      2,
    )}\n`,
    "package-lock.json": `${JSON.stringify(
      {
        name: "flowdesk",
        version,
        lockfileVersion: 3,
        requires: true,
        packages: {
          "": { name: "flowdesk", version },
        },
      },
      null,
      2,
    )}\n`,
    "Cargo.toml": [
      "[workspace]",
      'resolver = "2"',
      'members = ["src-tauri"]',
      "",
      "[package]",
      'name = "flowdesk"',
      `version = "${version}"`,
      'edition = "2021"',
      "",
    ].join("\n"),
    "src-tauri/Cargo.toml": [
      "[package]",
      'name = "flowdesk-desktop"',
      `version = "${version}"`,
      'edition = "2021"',
      "",
    ].join("\n"),
    "Cargo.lock": [
      "version = 4",
      "",
      "[[package]]",
      'name = "flowdesk"',
      `version = "${version}"`,
      "dependencies = [",
      ' "axum",',
      "]",
      "",
      "[[package]]",
      'name = "flowdesk-desktop"',
      `version = "${version}"`,
      "dependencies = [",
      ' "flowdesk",',
      "]",
      "",
      "[[package]]",
      'name = "flowdesk-common"',
      'version = "0.1.0"',
      "",
    ].join("\n"),
    "src-tauri/tauri.conf.json": `${JSON.stringify(
      { productName: "flowdesk", version },
      null,
      2,
    )}\n`,
    "README.md": [
      "# FlowDesk",
      "",
      `| \`GET\` | \`/api/version\` | \`{"version": "${version}", "name": "flowdesk"}\` |`,
      "",
      "```text",
      `└── version                   # ${version}`,
      "```",
      "",
    ].join("\n"),
    "DEVELOPMENT.md": [
      "# FlowDesk 项目开发规范",
      "",
      `- 版本号目前为 \`${version}\`，发布时需同步。`,
      "",
    ].join("\n"),
    "static/icon/app.rc": [
      'app ICON "static/icon/app.ico"',
      "1 VERSIONINFO",
      `FILEVERSION ${csv}`,
      `PRODUCTVERSION ${csv}`,
      "BEGIN",
      "END",
      "",
    ].join("\n"),
    "CHANGELOG.md": [
      "## [Unreleased]",
      "",
      "- pending",
      "",
      `## [${version}]`,
      "",
      "- fixture release note",
      "",
    ].join("\n"),
  };
}

function writeFixture(root, overrides = {}) {
  writeFiles(root, { ...fixtureFiles(), ...overrides });
}

function runGuard(root) {
  return spawnSync(process.execPath, [script, root], { encoding: "utf8" });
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
    const lock = fixtureFiles()["Cargo.lock"];
    expect(lockfilePackageVersion(lock, "flowdesk")).toBe(VERSION);
    expect(lockfilePackageVersion(lock, "flowdesk-desktop")).toBe(VERSION);
  });

  it("pads app.rc versions to four comma-separated fields", () => {
    expect(versionCsv("3.7.0")).toBe("3,7,0,0");
  });
});

describe("repository release version", () => {
  it("passes for the current repository", () => {
    const result = checkRelease(repoRoot);
    expect(result.version).toBe(VERSION);
    expect(result.errors).toEqual([]);

    const run = spawnSync(process.execPath, [script], {
      cwd: repoRoot,
      encoding: "utf8",
    });
    expect(run.status).toBe(0);
    expect(run.stdout).toContain(`Release version ${VERSION}`);
  });

  it("passes on a complete fixture and supports --notes", () => {
    const root = tempRoot();
    writeFixture(root);
    const result = checkRelease(root);
    expect(result.errors).toEqual([]);
    expect(result.notes).toBe("- fixture release note");

    const run = runGuard(root);
    expect(run.status).toBe(0);
    expect(run.stdout).toContain(`Release version ${VERSION}`);

    const notesRun = spawnSync(process.execPath, [script, root, "--notes"], {
      encoding: "utf8",
    });
    expect(notesRun.status).toBe(0);
    expect(notesRun.stdout).toBe("- fixture release note");
  });

  it("fails when Cargo.lock versions drift", () => {
    const lock = fixtureFiles()["Cargo.lock"];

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
    const lock = JSON.parse(fixtureFiles()["package-lock.json"]);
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
      "README.md": fixtureFiles()["README.md"].replace(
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
      "README.md": fixtureFiles()["README.md"].replace(`# ${VERSION}`, "# 3.6.0"),
    });
    const run = runGuard(root);
    expect(run.status).toBe(1);
    expect(run.stderr).toContain("README.md project structure");
  });

  it("fails when the DEVELOPMENT.md version drifts", () => {
    const root = tempRoot();
    writeFixture(root, {
      "DEVELOPMENT.md": fixtureFiles()["DEVELOPMENT.md"].replace(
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
      "static/icon/app.rc": fixtureFiles()["static/icon/app.rc"].replace(
        `FILEVERSION ${versionCsv(VERSION)}`,
        "FILEVERSION 3,6,0,0",
      ),
    });
    const run = runGuard(root);
    expect(run.status).toBe(1);
    expect(run.stderr).toContain("static/icon/app.rc FILEVERSION");
  });
});
