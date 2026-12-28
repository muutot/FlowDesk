// Verify that the release version is consistent across every shipped manifest
// and that CHANGELOG.md has a non-empty section for it.
import { readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const DEFAULT_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

/** Read the version from a Cargo.toml `[package]` section only. */
export function packageVersion(source, name = "Cargo.toml") {
  const start = source.search(/^\[package\]\s*$/m);
  if (start < 0) throw new Error(`${name}: [package] section not found`);
  // Skip the `[package]` heading itself so its `[` cannot match as the next
  // section heading at offset 0.
  const rest = source.slice(start + 1);
  const nextSection = rest.search(/^\[/m);
  const section = nextSection >= 0 ? rest.slice(0, nextSection) : rest;
  const match = section.match(/^\s*version\s*=\s*"([^"]+)"/m);
  if (!match) throw new Error(`${name}: [package] version field not found`);
  return match[1];
}

/** Read a package's version from a `[[package]]` block in Cargo.lock. */
export function lockfilePackageVersion(source, packageName, name = "Cargo.lock") {
  const blocks = source.split(/^\[\[package\]\]\s*$/m);
  for (const block of blocks) {
    const nameMatch = block.match(/^\s*name\s*=\s*"([^"]+)"/m);
    if (nameMatch?.[1] !== packageName) continue;
    const versionMatch = block.match(/^\s*version\s*=\s*"([^"]+)"/m);
    if (!versionMatch) {
      throw new Error(`${name}: package ${packageName} has no version field`);
    }
    return versionMatch[1];
  }
  throw new Error(`${name}: package ${packageName} not found`);
}

/** Convert "2.0.0" -> "2,0,0,0", matching scripts/build.rs. */
export function versionCsv(version) {
  return version.split(".").concat(["0", "0", "0", "0"]).slice(0, 4).join(",");
}

function readText(root, name) {
  return readFileSync(path.join(root, name), "utf8").replace(/\r\n/g, "\n");
}

export function checkRelease(root = DEFAULT_ROOT) {
  const baseRoot = path.resolve(root);
  const read = (name) => readText(baseRoot, name);
  const json = (name) => JSON.parse(read(name));

  const version = read("version").trim();
  const packageLock = json("package-lock.json");
  const cargoLock = read("Cargo.lock");
  const readme = read("README.md");
  const development = read("DEVELOPMENT.md");
  const appRc = read("static/icon/app.rc");

  const readmeExampleLine = readme
    .split("\n")
    .find((line) => line.includes("/api/version"));
  const readmeExampleVersion = readmeExampleLine?.match(
    /"version"\s*:\s*"([^"]+)"/,
  )?.[1];
  const readmeStructureVersion = readme.match(
    /[├└]──\s+version\s+#\s*(\S+)/,
  )?.[1];
  const developmentVersion = development.match(/版本号目前为\s*`([^`]+)`/)?.[1];
  const appRcVersion = appRc.match(/^FILEVERSION\s+(\S+)\s*$/m)?.[1];

  const expectedAppRcVersion = versionCsv(version);
  const entries = [
    ["package.json", json("package.json").version, version],
    ["package-lock.json", packageLock.version, version],
    [
      'package-lock.json packages[""].version',
      packageLock.packages?.[""]?.version,
      version,
    ],
    ["Cargo.toml", packageVersion(read("Cargo.toml"), "Cargo.toml"), version],
    [
      "src-tauri/Cargo.toml",
      packageVersion(read("src-tauri/Cargo.toml"), "src-tauri/Cargo.toml"),
      version,
    ],
    ["Cargo.lock flowdesk", lockfilePackageVersion(cargoLock, "flowdesk"), version],
    [
      "Cargo.lock flowdesk-desktop",
      lockfilePackageVersion(cargoLock, "flowdesk-desktop"),
      version,
    ],
    [
      "src-tauri/tauri.conf.json",
      json("src-tauri/tauri.conf.json").version,
      version,
    ],
    ["README.md /api/version example", readmeExampleVersion, version],
    ["README.md project structure", readmeStructureVersion, version],
    ["DEVELOPMENT.md version", developmentVersion, version],
    [
      "static/icon/app.rc FILEVERSION",
      appRcVersion,
      expectedAppRcVersion,
    ],
  ];

  const errors = entries
    .filter(([, actual, expected]) => actual !== expected)
    .map(([name, actual, expected]) =>
      actual === undefined
        ? `${name} is missing, expected ${expected}`
        : `${name} is ${actual}, expected ${expected}`,
    );

  const escapeRe = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const heading = escapeRe(`## [${version}]`);
  // Match until the next version heading or end of input. `(?![\s\S])` is the
  // true end-of-input assertion; JS treats `\z` as a literal `z`, and `$` is
  // line-anchored under /m.
  const releaseNotesPattern = new RegExp(
    `^${heading}\\s*\\n([\\s\\S]*?)(?=^## \\[|(?!\\s|[\\s\\S]))`,
    "m",
  );
  const notes = read("CHANGELOG.md").match(releaseNotesPattern)?.[1] ?? "";
  if (!notes.trim()) {
    errors.push(`CHANGELOG.md has no non-empty [${version}] section`);
  }

  return { version, notes: notes.trim(), errors };
}

function parseArgs(argv) {
  let root = process.env.FLOWDESK_RELEASE_ROOT
    ? path.resolve(process.env.FLOWDESK_RELEASE_ROOT)
    : DEFAULT_ROOT;
  let notes = false;
  for (const arg of argv) {
    if (arg === "--notes") {
      notes = true;
    } else if (arg.startsWith("--")) {
      throw new Error(`Unknown option: ${arg}`);
    } else {
      root = path.resolve(arg);
    }
  }
  return { root, notes };
}

export function main(argv = process.argv.slice(2)) {
  const { root, notes: wantNotes } = parseArgs(argv);
  const { version, notes, errors } = checkRelease(root);
  if (errors.length > 0) {
    throw new Error(errors.join("\n"));
  }
  if (wantNotes) {
    process.stdout.write(notes);
  } else {
    console.log(`Release version ${version}: manifests and changelog consistent`);
  }
}

if (
  process.argv[1] &&
  pathToFileURL(path.resolve(process.argv[1])).href === import.meta.url
) {
  try {
    main(process.argv.slice(2));
  } catch (error) {
    console.error(error instanceof Error ? error.message : String(error));
    process.exit(1);
  }
}
