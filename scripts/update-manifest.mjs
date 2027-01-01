// Signed update manifest tooling shared by release CI and unit tests.
// Produces `latest.json` + `latest.json.sig` for the in-app updater. The
// Ed25519 private key lives only in the CI secret FLOWDESK_UPDATE_SIGNING_KEY;
// the raw 32-byte public key is tracked in update-public-key.txt.
import {
  createHash,
  createPrivateKey,
  createPublicKey,
  generateKeyPairSync,
  sign,
  verify,
} from "node:crypto";
import {
  createReadStream,
  existsSync,
  mkdirSync,
  readFileSync,
  renameSync,
  statSync,
  unlinkSync,
  writeFileSync,
} from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

export const UPDATE_REPOSITORY = "muutot/FlowDesk";
export const MAX_PACKAGE_BYTES = 200 * 1024 * 1024;
export const MAX_NOTES_CHARS = 16 * 1024;
export const SIGNING_KEY_ENV = "FLOWDESK_UPDATE_SIGNING_KEY";
const PKCS8_ED25519_PREFIX = Buffer.from(
  "302e020100300506032b657004220420",
  "hex",
);
const SEMVER =
  /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-((?:0|[1-9]\d*|\d*[A-Za-z-][0-9A-Za-z-]*)(?:\.(?:0|[1-9]\d*|\d*[A-Za-z-][0-9A-Za-z-]*))*))?(?:\+([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?$/;
const RFC3339 =
  /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d{1,9})?(?:Z|[+-]\d{2}:\d{2})$/;

export function expectedInstallerName(version) {
  return `FlowDesk_${version}_x64-setup.exe`;
}

export function expectedAssetUrl(tag, name) {
  return `https://github.com/${UPDATE_REPOSITORY}/releases/download/${tag}/${name}`;
}

export function validateVersion(version) {
  if (!SEMVER.test(version)) {
    throw new Error(`Invalid update version: ${version}`);
  }
  return version;
}

export function parseChecksums(text) {
  const entries = new Map();
  const lines = String(text).split(/\r?\n/);
  for (const line of lines) {
    if (line.trim() === "") continue;
    const match = /^([0-9a-f]{64}) {2}(.+)$/.exec(line);
    const matchBinary = /^([0-9a-f]{64}) \*(.+)$/.exec(line);
    const parsed = match ?? matchBinary;
    if (!parsed) {
      throw new Error(`Malformed sha256sums line: ${line}`);
    }
    const [, hash, name] = parsed;
    if (
      name.startsWith("/") ||
      name.includes("\\") ||
      name.includes("..") ||
      /\s/.test(name)
    ) {
      throw new Error(`Unsafe checksum path: ${name}`);
    }
    if (entries.has(name)) {
      throw new Error(`Duplicate checksum entry: ${name}`);
    }
    entries.set(name, hash);
  }
  return entries;
}

/** Enforce the same 200 MB upper bound as the in-app updater. */
export function assertPackageSize(size, label = "update package") {
  if (!Number.isFinite(size) || size <= 0) {
    throw new Error(`Missing or empty ${label}`);
  }
  if (size > MAX_PACKAGE_BYTES) {
    throw new Error(`${label} exceeds ${MAX_PACKAGE_BYTES} bytes`);
  }
  return size;
}

export function sha256File(file) {
  return new Promise((resolve, reject) => {
    const hash = createHash("sha256");
    const stream = createReadStream(file);
    stream.on("error", reject);
    stream.on("data", (chunk) => hash.update(chunk));
    stream.on("end", () => resolve(hash.digest("hex")));
  });
}

/** Generate an Ed25519 keypair; `publicKey` is raw 32-byte base64. */
export function generateKeyPair() {
  const { publicKey, privateKey } = generateKeyPairSync("ed25519");
  const spki = publicKey.export({ format: "der", type: "spki" });
  const pkcs8 = privateKey.export({ format: "der", type: "pkcs8" });
  return {
    publicKey: spki.subarray(spki.length - 32).toString("base64"),
    privateKey: pkcs8.toString("base64"),
  };
}

/** Parse the CI secret: base64 PKCS8 DER or a raw 32-byte seed. */
export function parseSigningKey(secret) {
  if (!secret || !String(secret).trim()) {
    throw new Error(`Missing ${SIGNING_KEY_ENV}`);
  }
  const raw = Buffer.from(String(secret).trim(), "base64");
  if (raw.length === 32) {
    return createPrivateKey({
      key: Buffer.concat([PKCS8_ED25519_PREFIX, raw]),
      format: "der",
      type: "pkcs8",
    });
  }
  if (raw.length === 48) {
    try {
      const key = createPrivateKey({ key: raw, format: "der", type: "pkcs8" });
      if (key.asymmetricKeyType !== "ed25519") {
        throw new Error("key is not Ed25519");
      }
      return key;
    } catch {
      throw new Error(`${SIGNING_KEY_ENV} is not a valid Ed25519 PKCS8 key`);
    }
  }
  throw new Error(
    `${SIGNING_KEY_ENV} must be base64 PKCS8 DER or 32-byte seed`,
  );
}

export function publicKeyBase64(privateKey) {
  const spki = createPublicKey(privateKey).export({
    format: "der",
    type: "spki",
  });
  return spki.subarray(spki.length - 32).toString("base64");
}

export async function buildManifest({
  version,
  tag,
  publishedAt,
  notes,
  checksumsText,
  files,
  root = process.cwd(),
}) {
  validateVersion(version);
  if (tag !== `v${version}`) {
    throw new Error(`Tag ${tag} does not match version ${version}`);
  }
  if (!RFC3339.test(publishedAt) || Number.isNaN(Date.parse(publishedAt))) {
    throw new Error(`publishedAt must be RFC3339: ${publishedAt}`);
  }
  if (typeof notes !== "string" || notes.trim().length === 0) {
    throw new Error("Release notes are required");
  }
  if (Array.from(notes).length > MAX_NOTES_CHARS) {
    throw new Error(`Release notes exceed ${MAX_NOTES_CHARS} characters`);
  }
  const checksums = parseChecksums(checksumsText);
  const installerName = expectedInstallerName(version);
  const assets = [];

  const addAsset = async (kind, name, file) => {
    const stats = statSync(file);
    if (!stats.isFile()) {
      throw new Error(`Missing ${kind} asset: ${file}`);
    }
    assertPackageSize(stats.size, `${kind} asset`);
    const expected = checksums.get(name);
    if (!expected) {
      throw new Error(`sha256sums.txt is missing ${name}`);
    }
    const actual = await sha256File(file);
    if (actual !== expected) {
      throw new Error(`SHA-256 mismatch for ${name}`);
    }
    assets.push({
      kind,
      name,
      url: expectedAssetUrl(tag, name),
      size: stats.size,
      sha256: actual,
    });
  };

  const installerFile = path.resolve(root, files.installer);
  if (path.basename(installerFile) !== installerName) {
    throw new Error(
      `Installer must be named ${installerName}, got ${path.basename(installerFile)}`,
    );
  }
  await addAsset("nsis", installerName, installerFile);
  if (files.portable) {
    const portableFile = path.resolve(root, files.portable);
    if (path.basename(portableFile) !== "flowdesk-desktop.exe") {
      throw new Error("Portable asset must be named flowdesk-desktop.exe");
    }
    await addAsset("portable", "flowdesk-desktop.exe", portableFile);
  }
  return {
    schemaVersion: 1,
    version,
    tag,
    publishedAt,
    notes,
    assets,
  };
}

/** Sign raw manifest bytes with Ed25519 and verify against the public key. */
export function signManifest(manifestText, privateKey, expectedPublicKey) {
  const publicKey = publicKeyBase64(privateKey);
  if (expectedPublicKey && publicKey !== expectedPublicKey.trim()) {
    throw new Error("Signing key does not match the tracked update public key");
  }
  const signature = sign(null, Buffer.from(manifestText, "utf8"), privateKey);
  const key = createPublicKey({
    key: Buffer.concat([
      Buffer.from("302a300506032b6570032100", "hex"),
      Buffer.from(publicKey, "base64"),
    ]),
    format: "der",
    type: "spki",
  });
  if (!verify(null, Buffer.from(manifestText, "utf8"), key, signature)) {
    throw new Error("Generated signature failed verification");
  }
  return signature.toString("base64");
}

function writeAtomic(file, data) {
  mkdirSync(path.dirname(file), { recursive: true });
  const temp = `${file}.tmp`;
  try {
    writeFileSync(temp, data);
    renameSync(temp, file);
  } catch (error) {
    try {
      unlinkSync(temp);
    } catch {
      // Best-effort temp cleanup.
    }
    throw error;
  }
}

function parseFlags(argv) {
  const flags = {};
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (!arg.startsWith("--")) {
      throw new Error(`Unexpected argument: ${arg}`);
    }
    const key = arg.slice(2);
    const value = argv[++i];
    if (value === undefined || value.startsWith("--")) {
      throw new Error(`Missing value for --${key}`);
    }
    flags[key] = value;
  }
  return flags;
}

export async function runCli(argv, cwd = process.cwd(), env = process.env) {
  const [command, ...rest] = argv;
  if (command === "keygen") {
    const flags = parseFlags(rest);
    const keys = generateKeyPair();
    if (flags["write-public-key"]) {
      writeAtomic(
        path.resolve(cwd, flags["write-public-key"]),
        `${keys.publicKey}\n`,
      );
    }
    process.stdout.write(
      `Public key: ${keys.publicKey}\n` +
        `Add this private key as GitHub secret ${SIGNING_KEY_ENV}:\n` +
        `${keys.privateKey}\n`,
    );
    return;
  }
  if (command === "sign") {
    const flags = parseFlags(rest);
    for (const required of [
      "version",
      "tag",
      "notes-file",
      "checksums",
      "installer",
      "output-dir",
    ]) {
      if (!flags[required]) {
        throw new Error(`Missing --${required}`);
      }
    }
    const root = path.resolve(cwd);
    const notes = readFileSync(path.resolve(root, flags["notes-file"]), "utf8");
    const publishedAt = flags["published-at"] ?? new Date().toISOString();
    const manifest = await buildManifest({
      version: flags.version,
      tag: flags.tag,
      publishedAt,
      notes,
      checksumsText: readFileSync(path.resolve(root, flags.checksums), "utf8"),
      files: {
        installer: flags.installer,
        portable: flags.portable,
      },
      root,
    });
    const publicKeyFile = path.resolve(
      root,
      flags["public-key-file"] ?? "update-public-key.txt",
    );
    if (!existsSync(publicKeyFile)) {
      throw new Error(`Missing update public key file: ${publicKeyFile}`);
    }
    const expectedPublicKey = readFileSync(publicKeyFile, "utf8").trim();
    const privateKey = parseSigningKey(env[SIGNING_KEY_ENV]);
    const manifestText = `${JSON.stringify(manifest, null, 2)}\n`;
    const signature = signManifest(manifestText, privateKey, expectedPublicKey);
    const outputDir = path.resolve(root, flags["output-dir"]);
    writeAtomic(path.join(outputDir, "latest.json"), manifestText);
    writeAtomic(path.join(outputDir, "latest.json.sig"), `${signature}\n`);
    process.stdout.write(
      `Signed update manifest ${manifest.version} (${manifest.assets.length} assets)\n`,
    );
    return;
  }
  throw new Error("Usage: update-manifest.mjs <keygen|sign> [options]");
}

if (
  process.argv[1] &&
  path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)
) {
  runCli(process.argv.slice(2)).catch((error) => {
    console.error(error instanceof Error ? error.message : error);
    process.exit(1);
  });
}
