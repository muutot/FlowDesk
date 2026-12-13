// Verify that the release version is consistent across every shipped manifest
// and that CHANGELOG.md has a non-empty section for it.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import path from "node:path";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const read = (name) => readFileSync(path.join(root, name), "utf8");
const json = (name) => JSON.parse(read(name));
const field = (name, regex) => {
  const match = read(name).match(regex);
  if (!match) throw new Error(`${name}: version field not found`);
  return match[1];
};

const version = read("version").trim();
const actual = {
  "package.json": json("package.json").version,
  "package-lock.json": json("package-lock.json").version,
  "Cargo.toml": field("Cargo.toml", /^version\s*=\s*"([^"]+)"/m),
  "src-tauri/Cargo.toml": field("src-tauri/Cargo.toml", /^version\s*=\s*"([^"]+)"/m),
  "src-tauri/tauri.conf.json": json("src-tauri/tauri.conf.json").version,
};

const errors = Object.entries(actual)
  .filter(([, value]) => value !== version)
  .map(([name, value]) => `${name} is ${value}, expected ${version}`);

const escaped = version.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
const notes = read("CHANGELOG.md").match(
  new RegExp(`^## \\[${escaped}\\]\\s*\\n([\\s\\S]*?)(?=^## \\[|\\z)`, "m"),
)?.[1];
if (!notes || !notes.trim()) {
  errors.push(`CHANGELOG.md has no non-empty [${version}] section`);
}

if (errors.length > 0) {
  console.error(errors.join("\n"));
  process.exit(1);
}
console.log(`Release version ${version}: manifests and changelog consistent`);
