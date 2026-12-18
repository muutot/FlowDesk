// Release safety guards shared by CI and unit tests: reject AVX-512
// instructions in the portable desktop binary and require every expected
// artifact before generating checksums.
import { createHash } from "node:crypto";
import { readFileSync, readdirSync, statSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const AVX512_REGISTER =
  /\b(?:zmm(?:3[01]|2\d|1\d|\d)|(?:ymm|xmm)(?:3[01]|2\d|1[6-9])|k[0-7])\b/i;

export const MAIN_EXE = "target/release/flowdesk-desktop.exe";
export const NSIS_DIR = "target/release/bundle/nsis";

/** Matching disassembly lines; empty means the binary stays on x86-64 baseline. */
export function findAvx512Hits(text, limit = 10) {
  const hits = [];
  for (const line of String(text).split(/\r?\n/)) {
    if (!AVX512_REGISTER.test(line)) continue;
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
    const hits = findAvx512Hits(await readAvxInput(args));
    if (hits.length > 0) {
      console.error(hits.join("\n"));
      throw new Error(
        "AVX-512 (zmm/high-ymm/high-xmm/k) instructions found - binary would crash on CPUs without AVX-512 (e.g. Raptor Lake)",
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
