import { createHash, createPublicKey, verify } from "node:crypto";
import {
  mkdtempSync,
  mkdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { afterEach, describe, expect, it } from "vitest";
import {
  MAX_PACKAGE_BYTES,
  SIGNING_KEY_ENV,
  assertPackageSize,
  buildManifest,
  expectedAssetUrl,
  generateKeyPair,
  parseChecksums,
  parseSigningKey,
  runCli,
  sha256File,
  signManifest,
} from "./update-manifest.mjs";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const tempDirs = [];

function tempDir(name) {
  const dir = mkdtempSync(
    path.join(os.tmpdir(), `flowdesk-update-script-${name}-`),
  );
  tempDirs.push(dir);
  return dir;
}

afterEach(() => {
  while (tempDirs.length > 0) {
    rmSync(tempDirs.pop(), { recursive: true, force: true });
  }
});

function verifyRaw(manifestText, signatureBase64, publicKeyBase64) {
  const key = createPublicKey({
    key: Buffer.concat([
      Buffer.from("302a300506032b6570032100", "hex"),
      Buffer.from(publicKeyBase64, "base64"),
    ]),
    format: "der",
    type: "spki",
  });
  return verify(
    null,
    Buffer.from(manifestText, "utf8"),
    key,
    Buffer.from(signatureBase64, "base64"),
  );
}

async function fixture(version = "4.2.0") {
  const root = tempDir(version);
  mkdirSync(path.join(root, "target", "release", "bundle", "nsis"), {
    recursive: true,
  });
  const installerName = `FlowDesk_${version}_x64-setup.exe`;
  const installer = path.join(
    root,
    "target",
    "release",
    "bundle",
    "nsis",
    installerName,
  );
  const portable = path.join(root, "target", "release", "flowdesk-desktop.exe");
  const installerBytes = Buffer.alloc(4096, 7);
  const portableBytes = Buffer.alloc(2048, 9);
  writeFileSync(installer, installerBytes);
  writeFileSync(portable, portableBytes);
  const installerHash = await sha256File(installer);
  const portableHash = await sha256File(portable);
  const sums = `${installerHash}  ${installerName}\n${portableHash}  flowdesk-desktop.exe\n`;
  writeFileSync(path.join(root, "sha256sums.txt"), sums);
  writeFileSync(
    path.join(root, "release_notes.md"),
    "## 更新内容\n- 签名更新清单\n",
  );
  return {
    root,
    installer,
    portable,
    installerName,
    installerHash,
    portableHash,
    sums,
  };
}

function captureStdout(fn) {
  const original = process.stdout.write.bind(process.stdout);
  let output = "";
  process.stdout.write = (chunk) => {
    output += String(chunk);
    return true;
  };
  return Promise.resolve()
    .then(fn)
    .finally(() => {
      process.stdout.write = original;
    })
    .then(() => output);
}

describe("update manifest release tooling", () => {
  it("tracks a valid raw Ed25519 public key", () => {
    const key = readFileSync(
      path.join(ROOT, "update-public-key.txt"),
      "utf8",
    ).trim();
    expect(Buffer.from(key, "base64")).toHaveLength(32);
    expect(key).not.toContain("SECRET");
    expect(key).not.toContain("{{");
  });

  it("generates a keypair, writes the public key and parses PKCS8 or raw seeds", async () => {
    const dir = tempDir("keygen");
    const output = await captureStdout(() =>
      runCli(["keygen", "--write-public-key", "update-public-key.txt"], dir),
    );
    const publicKey = readFileSync(
      path.join(dir, "update-public-key.txt"),
      "utf8",
    ).trim();
    expect(Buffer.from(publicKey, "base64")).toHaveLength(32);
    const privateKeyLine = output
      .split(/\r?\n/)
      .find((line) => /^[A-Za-z0-9+/]{40,}={0,2}$/.test(line));
    expect(privateKeyLine).toBeTruthy();
    const pkcs8 = Buffer.from(privateKeyLine, "base64");
    expect(pkcs8).toHaveLength(48);
    const fromPkcs8 = parseSigningKey(privateKeyLine);
    const rawSeed = pkcs8.subarray(pkcs8.length - 32).toString("base64");
    const fromSeed = parseSigningKey(rawSeed);
    const manifest = '{"schemaVersion":1}';
    expect(signManifest(manifest, fromPkcs8, publicKey)).toBe(
      signManifest(manifest, fromSeed, publicKey),
    );
  });

  it("builds and signs the exact manifest schema from sha256sums", async () => {
    const fx = await fixture();
    const manifest = await buildManifest({
      version: "4.2.0",
      tag: "v4.2.0",
      publishedAt: "2027-01-02T03:00:00Z",
      notes: "## 更新内容\n- 签名更新清单\n",
      checksumsText: fx.sums,
      files: { installer: fx.installer, portable: fx.portable },
      root: fx.root,
    });
    expect(manifest.schemaVersion).toBe(1);
    expect(manifest.version).toBe("4.2.0");
    expect(manifest.tag).toBe("v4.2.0");
    expect(manifest.assets).toEqual([
      {
        kind: "nsis",
        name: fx.installerName,
        url: expectedAssetUrl("v4.2.0", fx.installerName),
        size: 4096,
        sha256: fx.installerHash,
      },
      {
        kind: "portable",
        name: "flowdesk-desktop.exe",
        url: expectedAssetUrl("v4.2.0", "flowdesk-desktop.exe"),
        size: 2048,
        sha256: fx.portableHash,
      },
    ]);
    const keys = generateKeyPair();
    const manifestText = `${JSON.stringify(manifest, null, 2)}\n`;
    const signature = signManifest(
      manifestText,
      parseSigningKey(keys.privateKey),
      keys.publicKey,
    );
    expect(verifyRaw(manifestText, signature, keys.publicKey)).toBe(true);
    expect(verifyRaw(`${manifestText} `, signature, keys.publicKey)).toBe(
      false,
    );
  });

  it("sign CLI writes latest.json and latest.json.sig that verify with the tracked key", async () => {
    const fx = await fixture();
    const keys = generateKeyPair();
    writeFileSync(
      path.join(fx.root, "update-public-key.txt"),
      `${keys.publicKey}\n`,
    );
    const output = await captureStdout(() =>
      runCli(
        [
          "sign",
          "--version",
          "4.2.0",
          "--tag",
          "v4.2.0",
          "--published-at",
          "2027-01-02T03:00:00Z",
          "--notes-file",
          "release_notes.md",
          "--checksums",
          "sha256sums.txt",
          "--installer",
          fx.installer,
          "--portable",
          fx.portable,
          "--output-dir",
          "target/release/update",
        ],
        fx.root,
        { [SIGNING_KEY_ENV]: keys.privateKey },
      ),
    );
    expect(output).toContain("Signed update manifest 4.2.0");
    const manifestText = readFileSync(
      path.join(fx.root, "target", "release", "update", "latest.json"),
      "utf8",
    );
    const signature = readFileSync(
      path.join(fx.root, "target", "release", "update", "latest.json.sig"),
      "utf8",
    ).trim();
    expect(verifyRaw(manifestText, signature, keys.publicKey)).toBe(true);
    const parsed = JSON.parse(manifestText);
    expect(parsed.assets).toHaveLength(2);
    expect(parsed.assets[0].sha256).toBe(
      createHash("sha256").update(readFileSync(fx.installer)).digest("hex"),
    );
  });

  it("rejects missing secret, wrong key, mismatched version or filename and bad checksums", async () => {
    const fx = await fixture();
    const keys = generateKeyPair();
    writeFileSync(
      path.join(fx.root, "update-public-key.txt"),
      `${keys.publicKey}\n`,
    );
    const args = [
      "sign",
      "--version",
      "4.2.0",
      "--tag",
      "v4.2.0",
      "--published-at",
      "2027-01-02T03:00:00Z",
      "--notes-file",
      "release_notes.md",
      "--checksums",
      "sha256sums.txt",
      "--installer",
      fx.installer,
      "--output-dir",
      "target/release/update",
    ];
    await expect(runCli(args, fx.root, {})).rejects.toThrow(SIGNING_KEY_ENV);
    const other = generateKeyPair();
    await expect(
      runCli(args, fx.root, { [SIGNING_KEY_ENV]: other.privateKey }),
    ).rejects.toThrow("does not match the tracked update public key");
    await expect(
      runCli(
        ["sign", ...args.slice(1, 4), "other", ...args.slice(5)],
        fx.root,
        { [SIGNING_KEY_ENV]: keys.privateKey },
      ),
    ).rejects.toThrow("does not match version");
    await expect(
      buildManifest({
        version: "4.2.0",
        tag: "v4.2.0",
        publishedAt: "2027-01-02T03:00:00Z",
        notes: "notes",
        checksumsText: fx.sums,
        files: { installer: fx.portable },
        root: fx.root,
      }),
    ).rejects.toThrow("Installer must be named FlowDesk_4.2.0_x64-setup.exe");
    await expect(
      buildManifest({
        version: "4.2.0",
        tag: "v4.2.0",
        publishedAt: "2027-01-02T03:00:00Z",
        notes: "notes",
        checksumsText: `${"0".repeat(64)}  ${fx.installerName}\n`,
        files: { installer: fx.installer },
        root: fx.root,
      }),
    ).rejects.toThrow("SHA-256 mismatch");
    await expect(
      buildManifest({
        version: "4.2.0",
        tag: "v4.2.0",
        publishedAt: "not-a-time",
        notes: "notes",
        checksumsText: fx.sums,
        files: { installer: fx.installer },
        root: fx.root,
      }),
    ).rejects.toThrow("publishedAt must be RFC3339");
    await expect(
      buildManifest({
        version: "4.2.0",
        tag: "v4.2.0",
        publishedAt: "2027-01-02T03:00:00Z",
        notes: " ",
        checksumsText: fx.sums,
        files: { installer: fx.installer },
        root: fx.root,
      }),
    ).rejects.toThrow("Release notes are required");
    expect(() => parseSigningKey("")).toThrow(SIGNING_KEY_ENV);
    expect(() => parseSigningKey("bm90LWEta2V5")).toThrow("must be base64");
    expect(() => assertPackageSize(MAX_PACKAGE_BYTES + 1)).toThrow("exceeds");
    expect(() => assertPackageSize(0)).toThrow("Missing or empty");
    expect(() => parseChecksums("abc  file.exe\n")).toThrow("Malformed");
    expect(() => parseChecksums(`${"a".repeat(64)}  ../file.exe\n`)).toThrow(
      "Unsafe",
    );
    expect(() =>
      parseChecksums(
        `${"a".repeat(64)}  file.exe\n${"b".repeat(64)}  file.exe\n`,
      ),
    ).toThrow("Duplicate");
  });
});
