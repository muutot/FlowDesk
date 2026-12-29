// Minimal Cargo.lock edits for a release version bump: only the workspace
// root packages' version lines may change; dependency drift belongs in its own
// verified commit.

export const ROOT_PACKAGES = ["flowdesk", "flowdesk-desktop"];

function escapePackageName(packageName) {
  return packageName.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function cargoLockRootPattern(packageName) {
  const escaped = escapePackageName(packageName);
  return new RegExp(
    `(\\[\\[package\\]\\]\\r?\\nname = "${escaped}"\\r?\\nversion = ")[^"]+(")`,
  );
}

/** Read one root package version from a Cargo.lock text. */
export function cargoLockRootVersion(lock, packageName) {
  const escaped = escapePackageName(packageName);
  const match = String(lock).match(
    new RegExp(
      `\\[\\[package\\]\\]\\r?\\nname = "${escaped}"\\r?\\nversion = "([^"]+)"`,
    ),
  );
  return match ? match[1] : null;
}

/** Replace the version lines of every root package, touching nothing else. */
export function replaceCargoLockRootVersions(lock, version, packages = ROOT_PACKAGES) {
  let result = String(lock);
  for (const packageName of packages) {
    const pattern = cargoLockRootPattern(packageName);
    if (!pattern.test(result)) {
      throw new Error(`Cargo.lock: package ${packageName} not found`);
    }
    result = result.replace(pattern, `$1${version}$2`);
  }
  return result;
}

/**
 * Normalize only the root packages' version lines so two lockfiles can be
 * compared for unrelated dependency drift.
 */
export function normalizeCargoLockRootVersions(lock, packages = ROOT_PACKAGES) {
  let result = String(lock).replace(/\r\n/g, "\n");
  for (const packageName of packages) {
    const pattern = cargoLockRootPattern(packageName);
    if (!pattern.test(result)) {
      throw new Error(`Cargo.lock: package ${packageName} not found`);
    }
    result = result.replace(pattern, "$1<version>$2");
  }
  return result;
}
