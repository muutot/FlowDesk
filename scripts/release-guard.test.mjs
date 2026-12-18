import { afterEach, describe, expect, it } from "vitest";
import { spawnSync } from "node:child_process";
import {
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import {
  MAIN_EXE,
  generateChecksums,
  findAvx512Hits,
  releaseArtifacts,
  sha256File,
} from "./release-guard.mjs";

const script = fileURLToPath(new URL("./release-guard.mjs", import.meta.url));
const repoRoot = path.resolve(path.dirname(script), "..");
const tempRoots = [];

function tempRoot() {
  const dir = mkdtempSync(path.join(os.tmpdir(), "flowdesk-release-guard-"));
  tempRoots.push(dir);
  return dir;
}

function writeArtifacts(
  root,
  { main = true, nsisDir = true, installers = ["flowdesk_3.5.3_x64-setup.exe"] } = {},
) {
  if (main) {
    const releaseDir = path.join(root, "target", "release");
    mkdirSync(releaseDir, { recursive: true });
    writeFileSync(path.join(root, MAIN_EXE), "desktop-exe-bytes");
  }
  if (nsisDir) {
    const dir = path.join(root, "target", "release", "bundle", "nsis");
    mkdirSync(dir, { recursive: true });
    for (const name of installers) {
      writeFileSync(path.join(dir, name), `installer:${name}`);
    }
  }
}

afterEach(() => {
  for (const dir of tempRoots.splice(0)) {
    rmSync(dir, { recursive: true, force: true });
  }
});

describe("AVX-512 disassembly guard", () => {
  it("detects zmm0-31, high ymm/xmm and k0-k7 registers", () => {
    for (const register of [
      "zmm0",
      "zmm1",
      "zmm7",
      "zmm8",
      "zmm10",
      "zmm16",
      "zmm31",
      "ymm16",
      "xmm31",
      "k0",
      "k1",
      "k7",
    ]) {
      const output = `  0000000140001000: 62 F1 7C 48 10 05  vmovups ${register}, zmmword ptr [rax]`;
      expect(findAvx512Hits(output), register).toHaveLength(1);
    }
    expect(
      findAvx512Hits("  0000000140001040: 62 F1 7C 48 10 05  vaddps zmm1{k1}{z}, zmm0, zmm2"),
    ).toHaveLength(1);
  });

  it("accepts baseline x86-64 disassembly", () => {
    const clean = [
      "  0000000140001000: C5 F8 77          vzeroupper",
      "  0000000140001010: C5 FC 10 00       vmovups ymm0, ymmword ptr [rax]",
      "  0000000140001020: C5 F0 10 00       vmovups xmm15, xmmword ptr [rax]",
      "  0000000140001030: 48 89 C1          mov rcx, rax",
    ].join("\n");
    expect(findAvx512Hits(clean)).toEqual([]);
    expect(findAvx512Hits("  0000000140001000: zmm32")).toEqual([]);
  });

  it("fails the CLI on hit output and passes on clean output", () => {
    const dir = tempRoot();
    const bad = path.join(dir, "bad.disasm.txt");
    writeFileSync(bad, "0000000140001000: vmovups zmm16, zmmword ptr [rax]\n");
    const badRun = spawnSync(process.execPath, [script, "avx-check", bad], {
      encoding: "utf8",
    });
    expect(badRun.status).toBe(1);
    expect(badRun.stderr).toContain("AVX-512");

    const clean = path.join(dir, "clean.disasm.txt");
    writeFileSync(clean, "0000000140001000: vmovups ymm0, ymmword ptr [rax]\n");
    const cleanRun = spawnSync(process.execPath, [script, "avx-check", clean], {
      encoding: "utf8",
    });
    expect(cleanRun.status).toBe(0);
    expect(cleanRun.stdout).toContain("OK: no AVX-512 instructions");
  });
});

describe("release artifact manifest and checksums", () => {
  it("requires the desktop exe and at least one non-empty NSIS installer", () => {
    const missingExe = tempRoot();
    expect(() => releaseArtifacts(missingExe)).toThrow(
      "Missing desktop executable",
    );

    const missingNsisDir = tempRoot();
    writeArtifacts(missingNsisDir, { nsisDir: false });
    expect(() => releaseArtifacts(missingNsisDir)).toThrow(
      "Missing NSIS bundle directory",
    );

    const emptyNsis = tempRoot();
    writeArtifacts(emptyNsis, { installers: [] });
    expect(() => releaseArtifacts(emptyNsis)).toThrow(
      "Missing NSIS installer",
    );

    const emptyInstaller = tempRoot();
    writeArtifacts(emptyInstaller);
    writeFileSync(
      path.join(
        emptyInstaller,
        "target",
        "release",
        "bundle",
        "nsis",
        "flowdesk_3.5.3_x64-setup.exe",
      ),
      "",
    );
    expect(() => releaseArtifacts(emptyInstaller)).toThrow(
      "Empty or invalid NSIS installer",
    );
  });

  it("writes sha256sums for every uploaded artifact", () => {
    const root = tempRoot();
    writeArtifacts(root, {
      installers: ["flowdesk_3.5.3_x64-setup.exe", "extra-setup.exe"],
    });
    const { files, lines, output } = generateChecksums(root);
    expect(files).toHaveLength(3);
    expect(lines).toEqual([
      `${sha256File(path.join(root, MAIN_EXE))}  flowdesk-desktop.exe`,
      `${sha256File(path.join(root, "target/release/bundle/nsis/extra-setup.exe"))}  extra-setup.exe`,
      `${sha256File(path.join(root, "target/release/bundle/nsis/flowdesk_3.5.3_x64-setup.exe"))}  flowdesk_3.5.3_x64-setup.exe`,
    ]);
    expect(readFileSync(output, "utf8").trim().split(/\r?\n/)).toEqual(lines);
    for (const line of lines) {
      expect(line).toMatch(/^[0-9a-f]{64}  [^\\/]+$/);
    }
  });

  it("fails checksum generation when the installer is missing", () => {
    const root = tempRoot();
    writeArtifacts(root, { installers: [] });
    const run = spawnSync(process.execPath, [script, "checksums"], {
      cwd: root,
      encoding: "utf8",
    });
    expect(run.status).toBe(1);
    expect(run.stderr).toContain("Missing NSIS installer");
  });

  it("keeps the release workflow and Rust baseline pinned", () => {
    const workflow = readFileSync(
      path.join(repoRoot, ".github", "workflows", "release.yml"),
      "utf8",
    );
    expect(workflow).toContain("node scripts/release-guard.mjs avx-check $disasm");
    expect(workflow).toContain("node scripts/release-guard.mjs checksums");
    expect(workflow).toContain("fail_on_unmatched_files: true");
    expect(workflow).not.toContain("zmm[0-7]");
    const cargoConfig = readFileSync(
      path.join(repoRoot, ".cargo", "config.toml"),
      "utf8",
    );
    expect(cargoConfig).toContain("target-cpu=x86-64");
  });
});
