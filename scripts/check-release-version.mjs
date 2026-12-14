// Verify that the release version is consistent across every shipped manifest
// and that CHANGELOG.md has a non-empty section for it.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import path from "node:path";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const read = (name) =>
  readFileSync(path.join(root, name), "utf8").replace(/\r\n/g, "\n");
const json = (name) => JSON.parse(read(name));
const packageVersion = (name) => {
  const source = read(name);
  const start = source.search(/^\[package\]\s*$/m);
  if (start < 0) throw new Error(`${name}: [package] section not found`);
  const rest = source.slice(start);
  const nextSection = rest.search(/^\[/m);
  const section = nextSection > 0 ? rest.slice(0, nextSection) : rest;
  const match = section.match(/^\s*version\s*=\s*"([^"]+)"/m);
  if (!match) throw new Error(`${name}: [package] version field not found`);
  return match[1];
};

const version = read("version").trim();
const actual = {
  "package.json": json("package.json").version,
  "package-lock.json": json("package-lock.json").version,
  "Cargo.toml": packageVersion("Cargo.toml"),
  "src-tauri/Cargo.toml": packageVersion("src-tauri/Cargo.toml"),
  "src-tauri/tauri.conf.json": json("src-tauri/tauri.conf.json").version,
};

const errors = Object.entries(actual)
  .filter(([, value]) => value !== version)
  .map(([name, value]) => `${name} is ${value}, expected ${version}`);

const escapeRe = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
const heading = escapeRe(`## [${version}]`);
// Match until the next version heading or end of input. `(?![\s\S])` is the
// true end-of-input assertion; JS treats `\z` as a literal `z`, and `$` is
// line-anchored under /m.
const releaseNotesPattern = new RegExp(
  `^${heading}\\s*\\n([\\s\\S]*?)(?=^## \\[|(?!\\s|[\\s\\S]))`,
  "m",
);
const notes = read("CHANGELOG.md").match(releaseNotesPattern)?.[1];
if (!notes || !notes.trim()) {
  errors.push(`CHANGELOG.md has no non-empty [${version}] section`);
}

if (errors.length > 0) {
  console.error(errors.join("\n"));
  process.exit(1);
}

if (process.argv[2] === "--notes") {
  process.stdout.write(notes.trim());
} else {
  console.log(`Release version ${version}: manifests and changelog consistent`);
}
