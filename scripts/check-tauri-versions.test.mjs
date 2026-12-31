import { afterEach, describe, expect, it } from "vitest";
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import {
  cargoLockVersion,
  checkTauriVersions,
  checkTauriVersionsAt,
  majorMinor,
  packageLockVersion,
} from "./check-tauri-versions.mjs";

const script = fileURLToPath(
  new URL("./check-tauri-versions.mjs", import.meta.url),
);
const repoRoot = path.resolve(path.dirname(script), "..");
const tempRoots = [];

const NPM_VERSIONS = {
  "@tauri-apps/api": "2.12.5",
  "@tauri-apps/cli": "2.12.5",
  "@tauri-apps/plugin-dialog": "2.8.4",
  "@tauri-apps/plugin-fs": "2.7.1",
};
const CARGO_VERSIONS = {
  tauri: "2.12.7",
  "tauri-plugin-dialog": "2.8.4",
  "tauri-plugin-fs": "2.7.1",
};

function packageLock(overrides = {}) {
  const versions = { ...NPM_VERSIONS, ...overrides };
  const packages = {};
  for (const [name, version] of Object.entries(versions)) {
    if (version === null) continue;
    packages[`node_modules/${name}`] = { version };
  }
  return JSON.stringify({ packages });
}

function cargoLock(overrides = {}) {
  const versions = { ...CARGO_VERSIONS, ...overrides };
  return Object.entries(versions)
    .filter(([, version]) => version !== null)
    .map(([name, version]) => `[[package]]\nname = "${name}"\nversion = "${version}"\n`)
    .join("\n");
}

function check(npmOverrides = {}, cargoOverrides = {}) {
  return checkTauriVersions({
    packageLock: packageLock(npmOverrides),
    cargoLock: cargoLock(cargoOverrides),
  }).errors;
}

afterEach(() => {
  for (const dir of tempRoots.splice(0)) {
    rmSync(dir, { recursive: true, force: true });
  }
});

describe("Tauri version parsing", () => {
  it("extracts major.minor from versions", () => {
    expect(majorMinor("2.12.5")).toBe("2.12");
    expect(majorMinor("v2.13.0-beta.1")).toBe("2.13");
    expect(majorMinor("broken")).toBeNull();
  });

  it("reads package-lock and Cargo.lock versions", () => {
    expect(packageLockVersion(packageLock(), "@tauri-apps/api")).toBe("2.12.5");
    expect(() =>
      packageLockVersion(packageLock({ "@tauri-apps/api": null }), "@tauri-apps/api"),
    ).toThrow("package @tauri-apps/api not found");
    expect(cargoLockVersion(cargoLock(), "tauri")).toBe("2.12.7");
    expect(() => cargoLockVersion(cargoLock({ tauri: null }), "tauri")).toThrow(
      "package tauri not found",
    );
  });
});

describe("Tauri npm/Rust version guard", () => {
  it("passes for the current repository", () => {
    expect(checkTauriVersionsAt(repoRoot).errors).toEqual([]);
    const run = spawnSync(process.execPath, [script], {
      cwd: repoRoot,
      encoding: "utf8",
    });
    expect(run.status).toBe(0);
    expect(run.stdout).toContain("match Cargo.lock major.minor");
  });

  it("accepts different patches within the same major.minor", () => {
    expect(check({ "@tauri-apps/api": "2.12.5" }, { tauri: "2.12.7" })).toEqual([]);
  });

  it("fails when @tauri-apps/api drifts to a new minor", () => {
    const errors = check({ "@tauri-apps/api": "2.13.0" });
    expect(errors.join("\n")).toContain("@tauri-apps/api 2.13.0 (2.13) does not match tauri 2.12.7 (2.12)");
  });

  it("fails when @tauri-apps/cli drifts to a new minor", () => {
    const errors = check({ "@tauri-apps/cli": "2.13.0" });
    expect(errors.join("\n")).toContain("@tauri-apps/cli");
  });

  it("fails when plugin-dialog drifts", () => {
    const errors = check({ "@tauri-apps/plugin-dialog": "2.9.0" });
    expect(errors.join("\n")).toContain("@tauri-apps/plugin-dialog 2.9.0 (2.9) does not match tauri-plugin-dialog 2.8.4 (2.8)");
  });

  it("fails when plugin-fs drifts", () => {
    const errors = check({ "@tauri-apps/plugin-fs": "2.8.0" });
    expect(errors.join("\n")).toContain("@tauri-apps/plugin-fs 2.8.0 (2.8) does not match tauri-plugin-fs 2.7.1 (2.7)");
  });

  it("fails when a Tauri npm package or Rust crate is missing", () => {
    expect(check({ "@tauri-apps/api": null }).join("\n")).toContain(
      "package-lock.json: package @tauri-apps/api not found",
    );
    expect(check({}, { tauri: null }).join("\n")).toContain(
      "Cargo.lock: package tauri not found",
    );
  });

  it("fails the CLI with a non-zero exit when a lockfile drifts", () => {
    const dir = mkdtempSync(path.join(os.tmpdir(), "flowdesk-tauri-versions-"));
    tempRoots.push(dir);
    writeFileSync(path.join(dir, "package-lock.json"), packageLock({ "@tauri-apps/api": "2.13.0" }));
    writeFileSync(path.join(dir, "Cargo.lock"), cargoLock());
    const run = spawnSync(process.execPath, [script, dir], { encoding: "utf8" });
    expect(run.status).toBe(1);
    expect(run.stderr).toContain("@tauri-apps/api 2.13.0 (2.13) does not match");
  });
});
