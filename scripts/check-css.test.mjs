import { afterEach, describe, expect, it } from "vitest";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { checkCssAt, cssErrors, findCssFiles } from "./check-css.mjs";

const script = fileURLToPath(new URL("./check-css.mjs", import.meta.url));
const repoRoot = path.resolve(path.dirname(script), "..");
const tempRoots = [];

afterEach(() => {
  for (const dir of tempRoots.splice(0)) {
    rmSync(dir, { recursive: true, force: true });
  }
});

describe("CSS syntax and value validation", () => {
  it("rejects the pre-fix invalid patterns", () => {
    expect(
      cssErrors(".insight-main > svg { background:rgba(255,255,255,.04)); }", "fixture.css")
        .join("\n"),
    ).toContain("fixture.css:1:");
    expect(
      cssErrors(".connection-icon { background:rgba(255,255,255,.04)); }", "fixture.css")
        .join("\n"),
    ).toContain("Unexpected input");
    expect(
      cssErrors(".topbar { box-shadow:0 10px 30px rgba(0,0,0,.1),; }", "fixture.css").join("\n"),
    ).toContain("trailing comma");
    expect(
      cssErrors(".panel { box-shadow:\n  0 1px 2px black,\n  ;\n}", "fixture.css").join("\n"),
    ).toContain("trailing comma");
    expect(cssErrors("a { color: red; } }", "fixture.css").join("\n")).toContain("fixture.css:1:");
    expect(cssErrors("a { color: red; ", "fixture.css").join("\n")).toContain("fixture.css:1:");
  });

  it("accepts the fixed equivalents and custom property fragments", () => {
    expect(
      cssErrors(
        [
          ".insight-main > svg { background:rgba(255,255,255,.04); }",
          ".connection-icon { background:rgba(255,255,255,.04); }",
          ".orb { background: radial-gradient(rgba(1,2,3,.22) 38%, transparent 70%); }",
          ".topbar { box-shadow:0 10px 30px rgba(0,0,0,.1); }",
          ":root { --comma-list: one, two,; }",
          ".panel { box-shadow:\n  0 1px 2px black,\n  0 2px 4px white;\n}",
        ].join("\n"),
        "fixture.css",
      ),
    ).toEqual([]);
  });

  it("passes for the current repository stylesheets", () => {
    const result = checkCssAt(repoRoot);
    expect(result.files.length).toBeGreaterThanOrEqual(3);
    expect(result.errors).toEqual([]);
    const run = spawnSync(process.execPath, [script], {
      cwd: repoRoot,
      encoding: "utf8",
    });
    expect(run.status).toBe(0);
    expect(run.stdout).toContain("CSS syntax checked");
  });

  it("fails the CLI on an invalid stylesheet under a root", () => {
    const dir = mkdtempSync(path.join(os.tmpdir(), "flowdesk-css-"));
    tempRoots.push(dir);
    mkdirSync(path.join(dir, "frontend"));
    writeFileSync(
      path.join(dir, "frontend", "styles.css"),
      ".broken { background:rgba(1,2,3,.4)); }",
    );
    expect(findCssFiles(path.join(dir, "frontend")).map((file) => path.basename(file))).toEqual([
      "styles.css",
    ]);
    const run = spawnSync(process.execPath, [script, dir], { encoding: "utf8" });
    expect(run.status).toBe(1);
    expect(run.stderr).toContain("frontend/styles.css");
  });
});
