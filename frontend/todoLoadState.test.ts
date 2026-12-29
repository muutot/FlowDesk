import { describe, expect, it } from "vitest";
import { resolveListLoadState } from "./todoLoadState";
import { todoPageSource as page } from "./todoPageSource.mjs";
import archive from "./TodoArchive.tsx?raw";

describe("resolveListLoadState", () => {
  it("首次加载显示 loading，加载成功且为空才显示 empty", () => {
    expect(
      resolveListLoadState({
        loading: true,
        loaded: false,
        error: "",
        count: 0,
      }),
    ).toBe("loading");
    expect(
      resolveListLoadState({
        loading: false,
        loaded: false,
        error: "",
        count: 0,
      }),
    ).toBe("loading");
    expect(
      resolveListLoadState({
        loading: false,
        loaded: true,
        error: "",
        count: 0,
      }),
    ).toBe("empty");
  });

  it("加载失败优先于空态与已有数量，成功后显示列表", () => {
    expect(
      resolveListLoadState({
        loading: false,
        loaded: false,
        error: "IPC 失败",
        count: 0,
      }),
    ).toBe("error");
    expect(
      resolveListLoadState({
        loading: true,
        loaded: true,
        error: "IPC 失败",
        count: 3,
      }),
    ).toBe("error");
    expect(
      resolveListLoadState({
        loading: false,
        loaded: true,
        error: "",
        count: 3,
      }),
    ).toBe("list");
    // A retry of an already loaded list keeps showing the rows while refreshing.
    expect(
      resolveListLoadState({
        loading: true,
        loaded: true,
        error: "",
        count: 2,
      }),
    ).toBe("list");
  });
});

describe("按需完成/归档加载失败有独立错误态与重试", () => {
  it("loadCompleted/loadArchive 记录专属错误并返回成功与否", () => {
    const completed = page.slice(
      page.indexOf("const loadCompleted = useCallback(async () => {"),
      page.indexOf("const loadArchive = useCallback(async () => {"),
    );
    expect(completed).toContain("setCompletedError(\"\");");
    expect(completed).toContain("setCompletedError(String(e));");
    expect(completed).toContain("setError(String(e));");
    expect(completed).toContain("return true;");
    expect(completed).toContain("return false;");
    const archiveLoader = page.slice(
      page.indexOf("const loadArchive = useCallback(async () => {"),
      page.indexOf("// Completed rows load only while", page.indexOf("const loadArchive = useCallback(async () => {")),
    );
    expect(archiveLoader).toContain("setArchiveError(\"\");");
    expect(archiveLoader).toContain("setArchiveError(String(e));");
    expect(archiveLoader).toContain("return true;");
    expect(archiveLoader).toContain("return false;");
  });

  it("已完成视图用 resolveListLoadState 区分错误和空态，重试调用 loadCompleted", () => {
    expect(page).toContain(
      "const completedViewState = resolveListLoadState({",
    );
    expect(page).toContain("error: completedError,");
    expect(page).toContain('completedViewState === "error"');
    expect(page).toContain("{completedError}");
    expect(page).toContain("onClick={() => void loadCompleted()}");
    expect(page).toContain("重试");
  });

  it("归档视图接收错误态与重试回调，错误时不显示空状态", () => {
    expect(page).toContain("error={archiveError}");
    expect(page).toContain("onRetry={() => void loadArchive()}");
    expect(archive).toContain(
      'import { resolveListLoadState } from "./todoLoadState";',
    );
    expect(archive).toContain("error?: string;");
    expect(archive).toContain("onRetry?: () => void;");
    expect(archive).toContain("resolveListLoadState({");
    expect(archive).toContain('viewState === "error"');
    expect(archive).toContain("<span>{error}</span>");
    expect(archive).toContain("onClick={onRetry}");
    const errorBranch = archive.slice(
      archive.indexOf('viewState === "error"'),
      archive.indexOf('viewState === "empty"'),
    );
    expect(errorBranch).not.toContain("归档是空的");
  });
});
