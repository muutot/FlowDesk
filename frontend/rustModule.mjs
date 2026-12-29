import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

function collect(dir, out) {
  const entries = fs
    .readdirSync(dir, { withFileTypes: true })
    .sort((a, b) => a.name.localeCompare(b.name));
  for (const entry of entries) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) collect(full, out);
    else if (entry.name.endsWith(".rs")) {
      out.push(fs.readFileSync(full, "utf8"));
    }
  }
}

// Read a Rust module as one string: the module file itself plus its child
// module directory (`foo.rs` + `foo/`), so tests keep working when a module is
// split into submodules without changing its public path.
export function readRustModule(target) {
  const file = target instanceof URL ? fileURLToPath(target) : target;
  const out = [];
  if (fs.existsSync(file) && fs.statSync(file).isFile()) {
    out.push(fs.readFileSync(file, "utf8"));
  }
  const dir = file.replace(/\.rs$/, "");
  if (fs.existsSync(dir) && fs.statSync(dir).isDirectory()) {
    collect(dir, out);
  }
  return out.join("\n");
}

// Read every Rust source file under a crate's `src/` directory as one string.
export function readRustTree(dir) {
  const root = dir instanceof URL ? fileURLToPath(dir) : dir;
  const out = [];
  collect(root, out);
  return out.join("\n");
}
