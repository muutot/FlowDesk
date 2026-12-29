import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const SOURCE_EXTENSIONS = [".ts", ".tsx", ".js", ".jsx", ".mjs"];

function collect(dir, out) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) collect(full, out);
    else if (SOURCE_EXTENSIONS.some((ext) => entry.name.endsWith(ext))) {
      out.push(full);
    }
  }
}

// Read a frontend module as one string: the module file itself plus its sibling
// directory with the same stem (`components.tsx` + `components/**`), so tests
// keep working when a module is split into submodules without changing its
// public path.
export function readModuleSources(target) {
  const file = target instanceof URL ? fileURLToPath(target) : target;
  const out = [];
  if (fs.existsSync(file) && fs.statSync(file).isFile()) {
    out.push(fs.readFileSync(file, "utf8"));
  }
  const dir = path.join(
    path.dirname(file),
    path.basename(file, path.extname(file)),
  );
  if (fs.existsSync(dir) && fs.statSync(dir).isDirectory()) {
    const files = [];
    collect(dir, files);
    const rel = (full) => path.relative(dir, full).split(path.sep).join("/");
    files.sort((a, b) => (rel(a) < rel(b) ? -1 : rel(a) > rel(b) ? 1 : 0));
    for (const full of files) out.push(fs.readFileSync(full, "utf8"));
  }
  return out.join("\n");
}
