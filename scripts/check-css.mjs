// Parse every frontend stylesheet with css-tree and reject invalid CSS syntax
// or declaration values (unmatched parentheses/braces, stray closing braces,
// trailing commas in shorthand lists). Existing style tests only inspect CSS
// as text, so malformed declarations could otherwise ship silently.
import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import * as csstree from "css-tree";

const DEFAULT_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

/** Collect CSS files under a directory, sorted for deterministic output. */
export function findCssFiles(dir) {
  const files = [];
  const walk = (current) => {
    for (const entry of readdirSync(current, { withFileTypes: true })) {
      if (entry.name === "node_modules" || entry.name.startsWith(".")) continue;
      const full = path.join(current, entry.name);
      if (entry.isDirectory()) walk(full);
      else if (entry.isFile() && entry.name.endsWith(".css")) files.push(full);
    }
  };
  walk(dir);
  return files.sort();
}

function offsetLocation(source, offset) {
  const before = source.slice(0, offset);
  const line = before.split("\n").length;
  const column = offset - before.lastIndexOf("\n");
  return `${line}:${column}`;
}

/** Validate bracket balance with the CSS tokenizer (strings/comments safe). */
function balanceErrors(source, name, errors) {
  const stack = [];
  const open = {
    "{-token": "}",
    "(-token": ")",
    "function-token": ")",
    "[-token": "]",
  };
  const close = { "}-token": "{", ")-token": "(", "]-token": "[" };
  csstree.tokenize(source, (type, start) => {
    const token = csstree.tokenNames[type];
    if (open[token]) {
      stack.push({ token, expected: open[token], start });
    } else if (close[token]) {
      const top = stack.pop();
      if (!top || top.expected !== token[0]) {
        errors.push(
          `${name}:${offsetLocation(source, start)}: unexpected ${token[0]}`,
        );
      }
    }
  });
  for (const entry of stack) {
    const closer = entry.token === "{-token" ? "}" : entry.expected;
    errors.push(
      `${name}:${offsetLocation(source, entry.start)}: unclosed block, expected ${closer}`,
    );
  }
}

/** Validate one CSS source; returns human-readable errors (empty means valid). */
export function cssErrors(source, name = "styles.css") {
  const text = String(source);
  const errors = [];
  balanceErrors(text, name, errors);
  let ast;
  try {
    ast = csstree.parse(text, {
      positions: true,
      onParseError(error) {
        const line = error.line ?? error.loc?.start?.line ?? 1;
        const column = error.column ?? error.loc?.start?.column ?? 1;
        errors.push(`${name}:${line}:${column}: ${error.message}`);
      },
    });
  } catch (error) {
    errors.push(`${name}: ${error instanceof Error ? error.message : String(error)}`);
    return errors;
  }
  csstree.walk(ast, {
    visit: "Declaration",
    enter(node) {
      if (node.property.startsWith("--")) return;
      const value = csstree.generate(node.value).trim();
      if (/,\s*$/.test(value)) {
        const line = node.loc?.start?.line ?? 1;
        errors.push(
          `${name}:${line}:${node.loc?.start?.column ?? 1}: ${node.property} has a trailing comma`,
        );
      }
    },
  });
  return errors;
}

/** Validate all CSS files under frontend/ at a repository root. */
export function checkCssAt(root = DEFAULT_ROOT) {
  const frontend = path.join(root, "frontend");
  const files = findCssFiles(frontend);
  const errors = [];
  for (const file of files) {
    const relative = path.relative(root, file).split(path.sep).join("/");
    errors.push(...cssErrors(readFileSync(file, "utf8"), relative));
  }
  return { files, errors };
}

export function main(argv = process.argv.slice(2)) {
  const root = argv[0] ? path.resolve(argv[0]) : DEFAULT_ROOT;
  const { files, errors } = checkCssAt(root);
  if (errors.length > 0) {
    throw new Error(errors.join("\n"));
  }
  console.log(`CSS syntax checked: ${files.length} stylesheet(s) valid`);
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
