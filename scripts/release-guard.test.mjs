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

  it("detects EVEX-encoded AVX-512 instructions using low registers", () => {
    const samples = [
      "  0000000140001000: 62 F2 FD 08 40 CF  vpmullq xmm1, xmm0, xmm7",
      "  0000000140001010: 62 F1 7D 08 66 C2  vpternlogd xmm0, xmm1, xmm2, 3",
      "  0000000140001020: 62 F2 7D 48 8D 00  vpermb ymm0, ymm0, ymmword ptr [rax]",
      "  0000000140001030: vpermb ymm0, ymm0, ymmword ptr [rax]",
      "  0000000140001040: vpternlogd xmm0, xmm1, xmm2, 1",
      "  0000000140001050: vpopcntd xmm0, xmm1",
      "  0000000140001060: vpcompressd xmm0, xmm1",
      "  0000000140001070: vpexpandd xmm0, xmm1",
    ];
    for (const sample of samples) {
      expect(findAvx512Hits(sample), sample).toHaveLength(1);
    }
  });

  it("does not flag VEX or scalar baseline instructions", () => {
    const clean = [
      "  0000000140001000: C5 F8 77          vzeroupper",
      "  0000000140001010: C5 FC 10 00       vmovups ymm0, ymmword ptr [rax]",
      "  0000000140001020: C4 E2 7D 58 C1    vaddps ymm0, ymm0, ymm1",
      "  0000000140001030: vaddps ymm0, ymm1, ymm2",
      "  0000000140001040: 48 89 C1          mov rcx, rax",
      "  0000000140001050: 66 0F 6F C1       movdqa xmm0, xmm1",
      // Dumpbin continuation lines hold only wrapped immediate bytes; a
      // wrapped immediate starting with 0x62 is not an EVEX prefix.
      "  00000001402030E1: 48 B8 73 65 74 79  mov         rax,7465646279746573h",
      "                    62 64 65 74",
      "  0000000140425695: F0 48 0F C1 05 F2  lock xadd   qword ptr [141C7B990h],rax",
      "                    62 85 01",
      // Embedded data in .text can decode as a lone 0x62 byte, not an EVEX
      // instruction with an opcode.
      "  0000000141566359: 62",
    ].join("\n");
    expect(findAvx512Hits(clean)).toEqual([]);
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

  it("fails closed on empty or unparseable disassembly input", () => {
    const dir = tempRoot();
    const empty = path.join(dir, "empty.disasm.txt");
    writeFileSync(empty, "");
    const emptyRun = spawnSync(process.execPath, [script, "avx-check", empty], {
      encoding: "utf8",
    });
    expect(emptyRun.status).toBe(1);
    expect(emptyRun.stderr).toContain("AVX-512");

    const garbage = path.join(dir, "garbage.disasm.txt");
    writeFileSync(garbage, "abc");
    const garbageRun = spawnSync(
      process.execPath,
      [script, "avx-check", garbage],
      { encoding: "utf8" },
    );
    expect(garbageRun.status).toBe(1);
    expect(garbageRun.stderr).toContain("AVX-512");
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
    expect(workflow).toContain(
      "node scripts/smoke-desktop.mjs target/release/flowdesk-desktop.exe",
    );
    expect(workflow).toContain('FLOWDESK_REQUIRE_TRAY_VISIBLE: "1"');
    expect(workflow).toContain("fail_on_unmatched_files: true");
    expect(workflow).not.toContain("zmm[0-7]");

    const buildJob =
      workflow.split(/^  build:\s*$/m)[1]?.split(/^  release:\s*$/m)[0] ?? "";
    const releaseJob =
      workflow.split(/^  release:\s*$/m)[1]?.split(/^  publish:\s*$/m)[0] ?? "";
    const publishJob =
      workflow.split(/^  publish:\s*$/m)[1] ?? "";
    expect(workflow).toMatch(/^permissions:\s*\n\s+contents:\s*read\s*$/m);
    // Only the draft-creation and publish jobs may write; verify/build jobs
    // inherit the read-only top-level default.
    expect(workflow.match(/^\s+contents:\s*write\s*$/gm)).toHaveLength(2);
    expect(buildJob).toContain("persist-credentials: false");
    expect(buildJob).not.toMatch(/contents:\s*write/);
    expect(releaseJob).toMatch(/permissions:\s*\n\s+contents:\s*write/);
    expect(publishJob).toMatch(/permissions:\s*\n\s+contents:\s*write/);
    expect(releaseJob).toContain("needs: [resolve, verify-frontend, verify-rust, build]");
    expect(releaseJob).toContain("draft: true");
    expect(releaseJob).toContain("body_path: release_notes.md");
    expect(publishJob).toContain("needs: [resolve, release]");
    expect(publishJob).toContain("--draft=false");
    expect(publishJob).toContain("--latest");
    expect(workflow).toContain("actions/upload-artifact@");
    expect(workflow).toContain("actions/download-artifact@");

    expect(workflow).toContain('toolchain: "1.101.0"');
    expect(workflow).toContain('node-version: "24.19.0"');
    expect(workflow).not.toMatch(/toolchain:\s*["']?stable/);
    expect(workflow).not.toMatch(/node-version:\s*["']?22["']?\b/);
    const cargoCommands = [
      ...workflow.matchAll(/^\s*(?:run:\s*)?(cargo\s+.+)$/gm),
    ].map((match) => match[1].trim());
    expect(cargoCommands.length).toBeGreaterThanOrEqual(2);
    for (const command of cargoCommands) {
      expect(command).toContain("--locked");
    }
    expect(workflow.indexOf("cargo metadata --locked")).toBeLessThan(
      workflow.indexOf("npm run dist"),
    );

    const dumpbinPos = workflow.indexOf("& $dumpbin /disasm");
    const dumpbinExitPos = workflow.indexOf("dumpbin failed with exit code");
    const disasmSizePos = workflow.indexOf("$disasmInfo.Length -lt 1MB");
    const avxCheckPos = workflow.indexOf(
      "node scripts/release-guard.mjs avx-check $disasm",
    );
    expect(workflow).toContain(
      'if ($LASTEXITCODE -ne 0) { throw "dumpbin failed with exit code $LASTEXITCODE" }',
    );
    expect(dumpbinPos).toBeGreaterThan(-1);
    expect(dumpbinExitPos).toBeGreaterThan(dumpbinPos);
    expect(disasmSizePos).toBeGreaterThan(dumpbinExitPos);
    expect(avxCheckPos).toBeGreaterThan(disasmSizePos);

    const cargoConfig = readFileSync(
      path.join(repoRoot, ".cargo", "config.toml"),
      "utf8",
    );
    expect(cargoConfig).toContain("target-cpu=x86-64");
  });

  it("keeps PR CI and dependency updates configured", () => {
    const ci = readFileSync(
      path.join(repoRoot, ".github", "workflows", "ci.yml"),
      "utf8",
    );
    expect(ci).toMatch(/^on:\s*\n\s+pull_request:/m);
    expect(ci).toMatch(/push:\s*\n\s+branches:\s*\[\s*main\s*\]/);
    expect(ci).toContain("cancel-in-progress: true");
    expect(ci).toMatch(/^permissions:\s*\n\s+contents:\s*read\s*$/m);
    expect(ci).toContain("persist-credentials: false");
    expect(ci).toContain('toolchain: "1.101.0"');
    expect(ci).toContain('node-version: "24.19.0"');
    expect(ci).toContain("npm ci");
    expect(ci).toContain("npm run check");
    expect(ci).toContain("cargo test --workspace --locked");
    expect(ci).toContain("fetch-depth: 0");
    expect(ci).toContain("scripts/hooks/commit-msg.mjs --range");

    const dependabot = readFileSync(
      path.join(repoRoot, ".github", "dependabot.yml"),
      "utf8",
    );
    for (const ecosystem of ["cargo", "npm", "github-actions"]) {
      expect(dependabot).toContain(`package-ecosystem: "${ecosystem}"`);
    }
    expect(dependabot.match(/interval:\s*"weekly"/g)).toHaveLength(3);
  });
});

describe("Tauri configuration hardening", () => {
  const config = JSON.parse(
    readFileSync(
      path.join(repoRoot, "src-tauri", "tauri.conf.json"),
      "utf8",
    ),
  );

  it("pins restrictive CSP directives and drops the unused asset protocol", () => {
    const security = config.app.security;
    const csp = security.csp;
    expect(csp).toContain("object-src 'none'");
    expect(csp).toContain("base-uri 'none'");
    expect(csp).toContain("frame-ancestors 'none'");
    expect(csp).toContain("img-src 'self' data:");
    expect(csp).not.toMatch(/\basset:/);
    expect(csp).not.toContain("asset.localhost");
    expect(security.assetProtocol).toBeUndefined();
  });

  it("keeps the main window hidden until setup finishes", () => {
    const main = config.app.windows.find((window) => window.label === "main");
    expect(main).toBeDefined();
    expect(main.visible).toBe(false);
  });
});
