// Release safety guards shared by CI and unit tests: reject AVX-512
// instructions in the portable desktop binary and require every expected
// artifact before generating checksums.
import { createHash } from "node:crypto";
import { readFileSync, readdirSync, statSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const AVX512_REGISTER =
  /\b(?:zmm(?:3[01]|2\d|1\d|\d)|(?:ymm|xmm)(?:3[01]|2\d|1[6-9])|k[0-7])\b/i;
// In 64-bit mode 0x62 is the EVEX prefix, which can encode AVX-512VL
// instructions that only use low-numbered xmm/ymm registers. Dumpbin wraps
// long instructions so immediate bytes such as `62 64 65 74` can start an
// unaddressed continuation line, and embedded data can decode as a bare `62`
// byte; only address-prefixed lines with at least one following byte count.
const AVX512_EVEX =
  /^\s*[0-9A-Fa-f]+:\s+62(?:\s+[0-9A-Fa-f]{2})+\s/i;
// Mnemonics that only exist in the AVX-512 (including VL/DQ/BW/VBMI) sets.
const AVX512_MNEMONIC =
  /\b(?:vpternlog[qd]|vpopcnt[qdwb]|vpcompress[qdwb]|vpexpand[qdwb]|vpmullq|vpermb|vpermw|vpermt2(?:ps|pd|[bdwq])|vpermi2(?:ps|pd|[bdwq])|vpmov[bwdq]2m|vpmovm2[bwdq]|vpblendm[bdwq]|vblendmp[ds]|vshuf[fi](?:32x4|64x2)|valign[qd]|vprol(?:vd|vq|[dq])|vpror(?:vd|vq|[dq])|vpshld(?:vd|vq|[wdq])|vpshrd(?:vd|vq|[wdq])|vpconflict[qd]|vplzcnt[qd]|vp2intersect[qd]|vpcmpu?[bdwq]|vptest(?:n)?m[bdwq]|vmovdqu(?:8|16|32|64)|vmovdqa(?:32|64)|vpxor[qd]|vpand(?:n)?[dq]|vpor[qd]|vfpclass(?:ps|pd|ss|sd)|vgetmant(?:ps|pd|ss|sd)|vgetexp(?:ps|pd|ss|sd)|vfixupimm(?:ps|pd|ss|sd)|vrndscale(?:ps|pd|ss|sd)|vreduce(?:ps|pd|ss|sd)|vrange(?:ps|pd|ss|sd)|vscalef(?:ps|pd|ss|sd)|vrcp14(?:ps|pd|ss|sd)|vrsqrt14(?:ps|pd|ss|sd))\b/i;
const DISASM_LINE = /^\s*[0-9A-Fa-f]+:\s+\S/;

export const MAIN_EXE = "target/release/flowdesk-desktop.exe";
export const NSIS_DIR = "target/release/bundle/nsis";

/** Matching disassembly lines; empty means the binary stays on x86-64 baseline. */
export function findAvx512Hits(text, limit = 10) {
  const hits = [];
  for (const line of String(text).split(/\r?\n/)) {
    if (
      !AVX512_REGISTER.test(line) &&
      !AVX512_EVEX.test(line) &&
      !AVX512_MNEMONIC.test(line)
    ) {
      continue;
    }
    hits.push(line.trim());
    if (hits.length >= limit) break;
  }
  return hits;
}

function requireNonEmptyFile(file, label) {
  let stats;
  try {
    stats = statSync(file);
  } catch {
    throw new Error(`Missing ${label}: ${file}`);
  }
  if (!stats.isFile() || stats.size === 0) {
    throw new Error(`Empty or invalid ${label}: ${file}`);
  }
}

/** Explicit artifact manifest: desktop exe plus at least one NSIS installer. */
export function releaseArtifacts(root) {
  const main = path.join(root, MAIN_EXE);
  requireNonEmptyFile(main, "desktop executable");
  const nsisPath = path.join(root, NSIS_DIR);
  let entries;
  try {
    entries = readdirSync(nsisPath, { withFileTypes: true });
  } catch {
    throw new Error(`Missing NSIS bundle directory: ${NSIS_DIR}`);
  }
  const installers = entries
    .filter((entry) => entry.isFile() && entry.name.toLowerCase().endsWith(".exe"))
    .map((entry) => path.join(nsisPath, entry.name))
    .sort();
  if (installers.length === 0) {
    throw new Error(`Missing NSIS installer in ${NSIS_DIR}`);
  }
  for (const installer of installers) {
    requireNonEmptyFile(installer, "NSIS installer");
  }
  return [main, ...installers];
}

export function sha256File(file) {
  return createHash("sha256").update(readFileSync(file)).digest("hex");
}

export function checksumLines(files) {
  return files.map((file) => `${sha256File(file)}  ${path.basename(file)}`);
}

export function generateChecksums(root) {
  const files = releaseArtifacts(root);
  const lines = checksumLines(files);
  const output = path.join(root, "sha256sums.txt");
  writeFileSync(output, lines.join("\n") + "\n", "utf8");
  return { files, lines, output };
}

function readAvxInput(args) {
  if (args[0]) return readFileSync(args[0], "utf8");
  return new Promise((resolve, reject) => {
    let input = "";
    process.stdin.setEncoding("utf8");
    process.stdin.on("data", (chunk) => {
      input += chunk;
    });
    process.stdin.on("end", () => resolve(input));
    process.stdin.on("error", reject);
  });
}

async function runCli() {
  const [command, ...args] = process.argv.slice(2);
  if (command === "avx-check") {
    const text = String(await readAvxInput(args));
    if (!text.trim()) {
      throw new Error(
        "Empty disassembly input - refusing to pass the AVX-512 guard",
      );
    }
    const hasDisassemblyLines = text
      .split(/\r?\n/)
      .some((line) => DISASM_LINE.test(line));
    if (!hasDisassemblyLines) {
      throw new Error(
        "No disassembly instruction lines found - refusing to pass the AVX-512 guard",
      );
    }
    const hits = findAvx512Hits(text);
    if (hits.length > 0) {
      console.error(hits.join("\n"));
      throw new Error(
        "AVX-512 (zmm/high-ymm/high-xmm/k/EVEX) instructions found - binary would crash on CPUs without AVX-512 (e.g. Raptor Lake)",
      );
    }
    console.log("OK: no AVX-512 instructions, portable across any x86-64 CPU");
    return;
  }
  if (command === "checksums") {
    const { files, lines } = generateChecksums(process.cwd());
    console.log(`Wrote sha256sums.txt for ${files.length} artifacts`);
    for (const line of lines) console.log(line);
    return;
  }
  throw new Error("Usage: release-guard.mjs <avx-check [file]|checksums>");
}

if (
  process.argv[1] &&
  path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)
) {
  runCli().catch((error) => {
    console.error(error instanceof Error ? error.message : String(error));
    process.exit(1);
  });
}
