// Keep user/developer docs aligned with the implementation they describe:
// schema versions, log/config enums, listener details and security notes drift
// easily when code changes, and release tests only check version numbers.
import { readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

const DEFAULT_ROOT = path.resolve(
  path.dirname(fileURLToPath(import.meta.url)),
  "..",
);

function tableRow(text, key) {
  const escaped = key.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  return (
    text
      .split("\n")
      .find((line) => new RegExp(`^\\|\\s*\`${escaped}\``).test(line)) ?? ""
  );
}

function schemaVersion(source, constant, name) {
  const match = source.match(
    new RegExp(`pub const ${constant}: u32 = (\\d+);`),
  );
  if (!match) throw new Error(`${name}: ${constant} not found`);
  return match[1];
}

/**
 * Compare the README/DEVELOPMENT documentation with the real source files.
 * Returns a list of human-readable inconsistencies (empty means consistent).
 */
export function checkDocsText({ readme, development, todoSource, meetingSource }) {
  const errors = [];
  const todoSchema = schemaVersion(todoSource, "TODO_SCHEMA_VERSION", "todo/src/todo.rs");
  const meetingSchema = schemaVersion(
    meetingSource,
    "MEETING_SCHEMA_VERSION",
    "todo/src/meeting.rs",
  );

  const devSchema = development.match(/TODO_SCHEMA_VERSION\s*=\s*(\d+)/)?.[1];
  if (devSchema !== todoSchema) {
    errors.push(
      `DEVELOPMENT.md TODO_SCHEMA_VERSION is ${devSchema ?? "missing"}, expected ${todoSchema}`,
    );
  }

  const readmeTodoSchema = readme.match(/`todos\.json`（schema v(\d+)/)?.[1];
  if (readmeTodoSchema !== todoSchema) {
    errors.push(
      `README todos.json schema is ${readmeTodoSchema ?? "missing"}, expected ${todoSchema}`,
    );
  }
  const readmeMeetingSchema = readme.match(/`meetings\.json`（schema v(\d+)/)?.[1];
  if (readmeMeetingSchema !== meetingSchema) {
    errors.push(
      `README meetings.json schema is ${readmeMeetingSchema ?? "missing"}, expected ${meetingSchema}`,
    );
  }

  const levelRow = tableRow(readme, "level");
  for (const level of ["trace", "debug", "info", "warn", "error", "off"]) {
    if (!levelRow.includes(level)) {
      errors.push(`README log level row is missing "${level}"`);
    }
  }
  const rotationRow = tableRow(readme, "rotation");
  for (const rotation of ["minutely", "hourly", "daily", "never"]) {
    if (!rotationRow.includes(rotation)) {
      errors.push(`README log rotation row is missing "${rotation}"`);
    }
  }
  const consoleRow = tableRow(readme, "console");
  if (!consoleRow.includes("config.log.console") || consoleRow.includes("--console")) {
    errors.push(
      "README log console row must document config.log.console and not the removed --console flag",
    );
  }
  const fileRow = tableRow(readme, "file");
  if (
    !fileRow.includes("`logs` directory") ||
    fileRow.includes("relative to exe")
  ) {
    errors.push(
      "README log file row must resolve relative paths under the portable logs directory",
    );
  }
  const updateModeRow = tableRow(readme, "update_mode");
  if (
    !/Ignored legacy key/i.test(updateModeRow) ||
    /DB save mode|"diff"|"full"/.test(updateModeRow)
  ) {
    errors.push("README update_mode row must describe the key as ignored");
  }

  const rawinputRow = tableRow(readme, '"rawinput"');
  if (!rawinputRow.includes("RIDEV_INPUTSINK")) {
    errors.push('README rawinput row must mention RIDEV_INPUTSINK');
  }
  for (const forbidden of ["WH_KEYBOARD_LL", "RIDEV_NOLEGACY", "message-only"]) {
    if (rawinputRow.includes(forbidden)) {
      errors.push(`README rawinput row must not mention ${forbidden}`);
    }
  }

  if (!readme.includes("db/crash.log") || !readme.includes("256 KiB")) {
    errors.push("README must document db/crash.log and its 256 KiB cap");
  }
  if (
    !readme.includes("_summary") ||
    !readme.includes("whitespace-only") ||
    readme.includes("**no authentication**")
  ) {
    errors.push(
      "README must describe plaintext _summary peaks, reject whitespace passphrases and document API request guards",
    );
  }
  for (const token of ["api_token", "Authorization: Bearer", "X-API-Token", "RIDEV_INPUTSINK"]) {
    if (!readme.includes(token)) {
      errors.push(`README is missing ${token}`);
    }
  }
  return errors;
}

export function checkDocs(root = DEFAULT_ROOT) {
  const read = (name) =>
    readFileSync(path.join(root, name), "utf8").replace(/\r\n/g, "\n");
  const errors = checkDocsText({
    readme: read("README.md"),
    development: read("DEVELOPMENT.md"),
    todoSource: read("todo/src/todo.rs"),
    meetingSource: read("todo/src/meeting.rs"),
  });
  return { errors };
}

describe("documentation consistency", () => {
  const root = DEFAULT_ROOT;
  const read = (name) =>
    readFileSync(path.join(root, name), "utf8").replace(/\r\n/g, "\n");
  const base = {
    readme: read("README.md"),
    development: read("DEVELOPMENT.md"),
    todoSource: read("todo/src/todo.rs"),
    meetingSource: read("todo/src/meeting.rs"),
  };

  it("matches the current README, DEVELOPMENT.md and source constants", () => {
    expect(checkDocs(root).errors).toEqual([]);
    expect(checkDocsText(base)).toEqual([]);
  });

  it("rejects stale schema and log enum documentation", () => {
    const staleSchema = {
      ...base,
      development: base.development.replace(
        /TODO_SCHEMA_VERSION\s*=\s*\d+/,
        "TODO_SCHEMA_VERSION = 8",
      ),
    };
    expect(checkDocsText(staleSchema).join("\n")).toContain(
      "DEVELOPMENT.md TODO_SCHEMA_VERSION",
    );

    const noOff = {
      ...base,
      readme: base.readme.replace(/`off`/, "`silent`"),
    };
    expect(checkDocsText(noOff).join("\n")).toContain('missing "off"');

    const noMinutely = {
      ...base,
      readme: base.readme.replace(/`"minutely"`, /, ""),
    };
    expect(checkDocsText(noMinutely).join("\n")).toContain('missing "minutely"');
  });

  it("rejects stale update_mode, listener and security descriptions", () => {
    const activeUpdateMode = {
      ...base,
      readme: base.readme.replace(
        /^\| `update_mode`.*$/m,
        '| `update_mode` | string | `"diff"` | DB save mode: `"diff"` or `"full"` |',
      ),
    };
    expect(checkDocsText(activeUpdateMode).join("\n")).toContain(
      "update_mode row must describe the key as ignored",
    );

    const oldRawinput = {
      ...base,
      readme: base.readme.replace(
        /^\| `"rawinput"`.*$/m,
        '| `"rawinput"` | Windows | `WH_KEYBOARD_LL` hook | Raw Input via hidden message-only window + `RIDEV_NOLEGACY` |',
      ),
    };
    const rawErrors = checkDocsText(oldRawinput).join("\n");
    expect(rawErrors).toContain("RIDEV_INPUTSINK");
    expect(rawErrors).toContain("WH_KEYBOARD_LL");
  });
});
