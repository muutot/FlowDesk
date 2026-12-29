import { describe, expect, it } from "vitest";
import {
  formatCommitErrors,
  validateCommitMessage,
} from "./commit-message.mjs";

describe("commit message validation", () => {
  it("accepts conventional English subjects", () => {
    for (const message of [
      "feat(todos): add Markdown export",
      "fix(ui): align floating network section and follow selected range",
      "docs: describe split frontend modules in README and DEVELOPMENT",
      "refactor(frontend): split TodoPage into header, list panel and dialog modules",
      "chore(release): bump version to 3.9.0",
      "feat(api)!: drop deprecated endpoint\n\nBREAKING CHANGE: removed",
      "revert(ui): restore previous sidebar width",
    ]) {
      const result = validateCommitMessage(message);
      expect(result.errors, message).toEqual([]);
      expect(result.skipped).toBe(false);
    }
  });

  it("rejects wrong types, scopes, capitalization and CJK text", () => {
    const cases = [
      ["release: bump version to 3.9.0", 'type "release" is not one of'],
      ["feat(Todos): add export", "must be lowercase"],
      ["feat(): add export", "scope must not be empty"],
      ["feat: Add export", "lowercase imperative"],
      ["feat(todos) add export", "subject must follow"],
      ["feat(todos): ", "subject must follow"],
      ["feat(todos): 添加导出", "must be English only"],
      ["feature(todos): add export", 'type "feature" is not one of'],
    ];
    for (const [message, expected] of cases) {
      const result = validateCommitMessage(message);
      expect(result.errors.length, message).toBeGreaterThan(0);
      expect(result.errors.join("\n"), message).toContain(expected);
    }
  });

  it("skips merge, revert and autosquash subjects", () => {
    for (const subject of [
      "Merge branch 'main'",
      'Revert "feat(todos): add export"',
      "fixup! feat(todos): add export",
      "squash! fix(ui): align section",
    ]) {
      expect(validateCommitMessage(subject).skipped, subject).toBe(true);
    }
  });

  it("formats failures with the commit hash", () => {
    const text = formatCommitErrors("1234567890abcdef", "feat: Bad", [
      "lowercase imperative",
    ]);
    expect(text).toContain("12345678 feat: Bad");
    expect(text).toContain("  - lowercase imperative");
  });
});
