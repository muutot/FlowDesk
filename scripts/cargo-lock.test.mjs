import { describe, expect, it } from "vitest";
import {
  cargoLockRootVersion,
  normalizeCargoLockRootVersions,
  replaceCargoLockRootVersions,
} from "./cargo-lock.mjs";

const lock = [
  "version = 4",
  "",
  "[[package]]",
  'name = "axum"',
  'version = "0.8.4"',
  "",
  "[[package]]",
  'name = "flowdesk"',
  'version = "3.8.0"',
  "dependencies = [",
  ' "axum",',
  "]",
  "",
  "[[package]]",
  'name = "flowdesk-desktop"',
  'version = "3.8.0"',
  "dependencies = [",
  ' "flowdesk",',
  "]",
  "",
  "[[package]]",
  'name = "flowdesk-common"',
  'version = "0.1.0"',
  "",
].join("\n");

describe("Cargo.lock root version helpers", () => {
  it("changes only the root package version lines", () => {
    const updated = replaceCargoLockRootVersions(lock, "3.9.0");
    expect(updated).toBe(
      lock
        .replace('name = "flowdesk"\nversion = "3.8.0"', 'name = "flowdesk"\nversion = "3.9.0"')
        .replace(
          'name = "flowdesk-desktop"\nversion = "3.8.0"',
          'name = "flowdesk-desktop"\nversion = "3.9.0"',
        ),
    );
    expect(updated).toContain('name = "axum"\nversion = "0.8.4"');
    expect(updated).toContain('name = "flowdesk-common"\nversion = "0.1.0"');
  });

  it("normalization detects unrelated dependency drift", () => {
    const bumped = replaceCargoLockRootVersions(lock, "3.9.0");
    expect(normalizeCargoLockRootVersions(bumped)).toBe(
      normalizeCargoLockRootVersions(lock),
    );
    const drifted = bumped.replace('version = "0.8.4"', 'version = "0.8.5"');
    expect(normalizeCargoLockRootVersions(drifted)).not.toBe(
      normalizeCargoLockRootVersions(lock),
    );
  });

  it("preserves CRLF line endings", () => {
    const crlf = lock.replace(/\n/g, "\r\n");
    const updated = replaceCargoLockRootVersions(crlf, "3.9.0");
    expect(updated).toBe(
      crlf
        .replace('name = "flowdesk"\r\nversion = "3.8.0"', 'name = "flowdesk"\r\nversion = "3.9.0"')
        .replace(
          'name = "flowdesk-desktop"\r\nversion = "3.8.0"',
          'name = "flowdesk-desktop"\r\nversion = "3.9.0"',
        ),
    );
  });

  it("reads named root package versions and rejects missing entries", () => {
    expect(cargoLockRootVersion(lock, "flowdesk")).toBe("3.8.0");
    expect(cargoLockRootVersion(lock, "flowdesk-desktop")).toBe("3.8.0");
    expect(cargoLockRootVersion(lock, "flowdesk-common")).toBe("0.1.0");
    expect(cargoLockRootVersion(lock, "missing-package")).toBeNull();
    expect(() => replaceCargoLockRootVersions(lock, "3.9.0", ["missing"])).toThrow(
      "package missing not found",
    );
  });
});
