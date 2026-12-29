import { describe, expect, it } from "vitest";
import {
  candidateDocs,
  evaluateDocGate,
  isDocumentedSource,
  isDocumentationPath,
} from "./doc-currency.mjs";

describe("documentation currency classification", () => {
  it("recognizes documented source files and excludes tests and docs", () => {
    for (const path of [
      "frontend/App.tsx",
      "frontend/service/network.ts",
      "frontend/network.css",
      "src/runtime/network.rs",
      "src-tauri/src/commands/network.rs",
      "src-tauri/capabilities/default.json",
      "todo/src/meeting/store.rs",
      "capture/src/network_monitor.rs",
    ]) {
      expect(isDocumentedSource(path), path).toBe(true);
    }
    for (const path of [
      "frontend/App.test.tsx",
      "frontend/network.wire.test.mjs",
      "frontend/appSource.mjs",
      "todo/src/meeting/tests/crud.rs",
      "todo/src/todo_reminder/tests.rs",
      "scripts/release.mjs",
      "README.md",
      "docs/RELEASE.md",
      "Cargo.toml",
      "package.json",
      ".github/workflows/release.yml",
    ]) {
      expect(isDocumentedSource(path), path).toBe(false);
    }
    expect(isDocumentationPath("RELEASE.md")).toBe(true);
    expect(isDocumentationPath(".agents/skills/flowdesk-release/SKILL.md")).toBe(
      true,
    );
    expect(candidateDocs()).toEqual(["README.md", "DEVELOPMENT.md", "CHANGELOG.md"]);
  });

  it("classifies edited, documented, structural and doc-only change sets", () => {
    expect(
      evaluateDocGate({ stagedPaths: ["README.md"], addedOrRemovedPaths: [] })
        .status,
    ).toBe("not-applicable");

    expect(
      evaluateDocGate({
        stagedPaths: ["frontend/App.tsx"],
        addedOrRemovedPaths: [],
      }).status,
    ).toBe("reminder");

    expect(
      evaluateDocGate({
        stagedPaths: ["frontend/App.tsx", "CHANGELOG.md"],
        addedOrRemovedPaths: [],
      }),
    ).toMatchObject({ status: "satisfied", referencesTouched: ["CHANGELOG.md"] });

    const missing = evaluateDocGate({
      stagedPaths: ["frontend/NewPanel.tsx"],
      addedOrRemovedPaths: ["frontend/NewPanel.tsx"],
    });
    expect(missing.status).toBe("missing");
    expect(missing.structural).toEqual(["frontend/NewPanel.tsx"]);
    expect(missing.refs).toEqual(["README.md", "DEVELOPMENT.md", "CHANGELOG.md"]);
  });
});
