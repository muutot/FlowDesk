// Verify that every Tauri JavaScript package in package-lock.json shares the
// same major.minor version as its Rust crate in Cargo.lock. Tauri rejects
// mismatched major.minor packages at build time, and Dependabot has bumped the
// npm side independently of Cargo.lock before.
import { readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const DEFAULT_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

export const VERSION_PAIRS = [
  { npm: "@tauri-apps/api", cargo: "tauri" },
  { npm: "@tauri-apps/cli", cargo: "tauri" },
  { npm: "@tauri-apps/plugin-dialog", cargo: "tauri-plugin-dialog" },
  { npm: "@tauri-apps/plugin-fs", cargo: "tauri-plugin-fs" },
];

/** Return "major.minor" for a semver string, or null when unparseable. */
export function majorMinor(version) {
  const match = String(version ?? "").trim().match(/^v?(\d+)\.(\d+)(?:\.|$)/);
  return match ? `${match[1]}.${match[2]}` : null;
}

/** Read one package's resolved version from package-lock.json text. */
export function packageLockVersion(source, packageName) {
  let lock;
  try {
    lock = JSON.parse(source);
  } catch (error) {
    throw new Error(`package-lock.json is not valid JSON: ${error.message}`);
  }
  const entry = lock?.packages?.[`node_modules/${packageName}`];
  if (!entry || typeof entry.version !== "string") {
    throw new Error(`package-lock.json: package ${packageName} not found`);
  }
  return entry.version;
}

/** Read one package's version from a `[[package]]` block in Cargo.lock. */
export function cargoLockVersion(source, packageName) {
  const blocks = String(source).replace(/\r\n/g, "\n").split(/^\[\[package\]\]\s*$/m);
  for (const block of blocks) {
    const nameMatch = block.match(/^\s*name\s*=\s*"([^"]+)"/m);
    if (nameMatch?.[1] !== packageName) continue;
    const versionMatch = block.match(/^\s*version\s*=\s*"([^"]+)"/m);
    if (!versionMatch) {
      throw new Error(`Cargo.lock: package ${packageName} has no version field`);
    }
    return versionMatch[1];
  }
  throw new Error(`Cargo.lock: package ${packageName} not found`);
}

/**
 * Compare each npm Tauri package with its Rust crate.
 * Returns human-readable errors (empty means every pair matches major.minor).
 */
export function checkTauriVersions({ packageLock, cargoLock }) {
  const errors = [];
  for (const { npm, cargo } of VERSION_PAIRS) {
    let npmVersion;
    let cargoVersion;
    try {
      npmVersion = packageLockVersion(packageLock, npm);
    } catch (error) {
      errors.push(error.message);
      continue;
    }
    try {
      cargoVersion = cargoLockVersion(cargoLock, cargo);
    } catch (error) {
      errors.push(error.message);
      continue;
    }
    const npmMinor = majorMinor(npmVersion);
    const cargoMinor = majorMinor(cargoVersion);
    if (!npmMinor) {
      errors.push(`${npm}: unparseable version ${npmVersion}`);
    } else if (!cargoMinor) {
      errors.push(`${cargo}: unparseable version ${cargoVersion}`);
    } else if (npmMinor !== cargoMinor) {
      errors.push(
        `${npm} ${npmVersion} (${npmMinor}) does not match ${cargo} ${cargoVersion} (${cargoMinor}); ` +
          "keep Tauri npm packages and Rust crates on the same major.minor release",
      );
    }
  }
  return { errors };
}

/** Check the package-lock.json and Cargo.lock at a repository root. */
export function checkTauriVersionsAt(root = DEFAULT_ROOT) {
  return checkTauriVersions({
    packageLock: readFileSync(path.join(root, "package-lock.json"), "utf8"),
    cargoLock: readFileSync(path.join(root, "Cargo.lock"), "utf8"),
  });
}

export function main(argv = process.argv.slice(2)) {
  const root = argv[0] ? path.resolve(argv[0]) : DEFAULT_ROOT;
  const { errors } = checkTauriVersionsAt(root);
  if (errors.length > 0) {
    throw new Error(errors.join("\n"));
  }
  console.log("Tauri npm packages match Cargo.lock major.minor versions");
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
