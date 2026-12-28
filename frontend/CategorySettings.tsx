import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Check, GitMerge, Pencil, Plus, Search, Trash2, X } from "lucide-react";
import { DropdownSelect, Note } from "./components";
import { AppIcon } from "./AppIcon";
import { nextCategoryId } from "./categoryId";
import { appName } from "./lib";
import type { CategoryDef } from "./service";
import * as service from "./service";

const PALETTE = [
  "#a78bfa",
  "#60a5fa",
  "#34d399",
  "#fbbf24",
  "#fb7185",
  "#c084fc",
  "#f472b6",
  "#94a3b8",
];

type Props = {
  assignments?: { app: string; category: string }[];
  /** App icons resolved from running processes (exe -> data URL). */
  icons?: Record<string, string>;
  /** Refresh token: bump after any change so the foreground charts re-fetch. */
  onChange: () => void;
};

type AssignTab = "assigned" | "other" | "pending";
const OTHER_CATEGORY_ID = "other";

/**
 * Settings panel for user-defined foreground app categories.
 * Modern compact layout (Linear/Raycast-style): categories as a chip cloud
 * with inline rename, app assignment as a searchable list. All edits apply
 * immediately; the foreground charts re-aggregate via `onChange`.
 */
export default function CategorySettings({
  assignments: initialAssignments,
  icons = {},
  onChange,
}: Props) {
  // Browser previews only implement read calls for categories; keep every
  // mutation control disabled so actions never appear to succeed and roll back.
  const editable = service.desktop;
  const [categories, setCategories] = useState<CategoryDef[]>([]);
  // The builtin "other" category is derived by name rules and gets its own
  // tab; it must not inflate the user-classified count.
  const userAssignments = useMemo(
    () => (initialAssignments ?? []).filter((a) => a.category !== OTHER_CATEGORY_ID),
    [initialAssignments],
  );
  const [assignments, setAssignments] = useState(userAssignments);
  useEffect(() => setAssignments(userAssignments), [userAssignments]);
  const [unclassified, setUnclassified] = useState<string[]>([]);
  const [loading, setLoading] = useState(false);
  const [name, setName] = useState("");
  const [color, setColor] = useState(PALETTE[0]);
  const [error, setError] = useState("");
  const [filter, setFilter] = useState("");
  const [assignTab, setAssignTab] = useState<AssignTab>("assigned");
  const [editingId, setEditingId] = useState<string | null>(null);
  const [chipFilter, setChipFilter] = useState<string | null>(null);
  const [mergeFrom, setMergeFrom] = useState<string | null>(null);
  // Click a category chip to filter the assigned list to that category.
  const [editName, setEditName] = useState("");
  const editRef = useRef<HTMLInputElement>(null);

  const refresh = useCallback(async () => {
    setLoading(true);
    setError("");
    try {
      const [cats, un] = await Promise.all([
        service.listCategories(),
        service.listUnclassifiedApps(),
      ]);
      setCategories(cats);
      setChipFilter((cur) =>
        cur && !cats.some((c) => c.id === cur) ? null : cur,
      );
      setUnclassified(un);
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  useEffect(() => {
    if (editingId) editRef.current?.focus();
  }, [editingId]);

  const catById = useMemo(
    () => new Map(categories.map((c) => [c.id, c])),
    [categories],
  );

  const apply = async (fn: () => Promise<void>) => {
    if (!editable) return;
    setError("");
    try {
      await fn();
      await refresh();
      onChange();
    } catch (e) {
      setError(String(e));
    }
  };

  // One-click path to the builtin "other" (No Kind) bucket, kept separate
  // from the "归类到…" dropdown so apps that belong nowhere need no menu trip.
  const assignToOther = (app: string) => {
    if (!editable) return;
    void apply(async () => {
      await service.assignAppCategory(app, OTHER_CATEGORY_ID);
    });
  };

  const [creating, setCreating] = useState(false);
  const create = () => {
    if (!editable) return;
    const trimmed = name.trim();
    if (!trimmed || creating) return;
    // Non-latin names (e.g. Chinese) slug to nothing; a plain "cat" fallback
    // would make the second such category fail the id unique constraint.
    // Fall back to a stable short hash of the name instead.
    const slug =
      trimmed.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");
    let hash = 0;
    for (const ch of trimmed) hash = (hash * 31 + ch.charCodeAt(0)) >>> 0;
    const base = slug || `cat-${hash.toString(36)}`;
    const id = nextCategoryId(base, catById.keys());
    setCreating(true);
    void apply(async () => {
      await service.createCategory({ id, name: trimmed, color });
      setName("");
    }).finally(() => setCreating(false));
  };

  const startRename = (cat: CategoryDef) => {
    if (!editable) return;
    setEditingId(cat.id);
    setEditName(cat.name);
  };

  const commitRename = () => {
    if (!editable) return;
    const id = editingId;
    const next = editName.trim();
    setEditingId(null);
    if (!id || !next) return;
    void apply(async () => {
      await service.updateCategory(id, { name: next });
    });
  };

  const needle = filter.trim().toLowerCase();
  const matchFilter = (s: string) =>
    !needle ||
    s.toLowerCase().includes(needle) ||
    appName(s).toLowerCase().includes(needle);
  const otherAssignments = (initialAssignments ?? []).filter(
    (a) => a.category === OTHER_CATEGORY_ID && matchFilter(a.app),
  );
  const assignedApps = useMemo(
    () => assignments.map((a) => a.app.toLowerCase()),
    [assignments],
  );
  const suggestions = unclassified.filter(
    (a) =>
      !assignedApps.includes(a.toLowerCase()) &&
      !otherAssignments.some((item) => item.app.toLowerCase() === a.toLowerCase()),
  );
  const filteredSuggestions = suggestions.filter(matchFilter);
  const filteredAssignments = assignments.filter(
    (a) => matchFilter(a.app) && (!chipFilter || a.category === chipFilter),
  );
  const allKnownApps = useMemo(() => {
    const apps = new Set<string>([
      ...unclassified,
      ...assignments.map((a) => a.app),
      ...otherAssignments.map((a) => a.app),
    ]);
    return [...apps].sort((a, b) => a.localeCompare(b));
  }, [unclassified, assignments, otherAssignments]);
  const mergeTargets = mergeFrom
    ? allKnownApps.filter((app) => app.toLowerCase() !== mergeFrom.toLowerCase())
    : [];
  const commitMerge = (from: string, to: string) => {
    if (!editable) return;
    setMergeFrom(null);
    if (to === from) return;
    if (
      !window.confirm(
        `把「${appName(from)}」合并到「${appName(to)}」？\n该操作会把旧名称的全部历史使用时长归入目标应用，且不可撤销。`,
      )
    )
      return;
    void apply(async () => {
      await service.mergeApp(from, to);
      setAssignments((prev) =>
        prev.map((a) =>
          a.app.toLowerCase() === from.toLowerCase() ? { ...a, app: to } : a,
        ),
      );
      setMergeFrom(null);
    });
  };

  return (
    <div className="cat-settings">
      <div className="cat-settings-head">
        <p>
          给应用自定义分类。分类变更后，前台时长按当前分类重新聚合，历史数据同步重归类。
        </p>
        {!editable && <Note>浏览器预览仅可查看分类，修改需在桌面端进行。</Note>}
        {error && <div className="cat-error">{error}</div>}
      </div>

      <div className="cat-create">
        <input
          aria-label="新分类名称"
          placeholder="新分类名称（如：工作）"
          maxLength={16}
          value={name}
          disabled={!editable}
          onChange={(e) => setName(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") create();
          }}
        />
        <div className="cat-palette" role="group" aria-label="分类颜色">
          {PALETTE.map((c) => (
            <button
              key={c}
              aria-label={`选择颜色 ${c}`}
              aria-pressed={color === c}
              className={color === c ? "selected" : ""}
              style={{ background: c }}
              disabled={!editable}
              onClick={() => {
                if (!editable) return;
                setColor(c);
              }}
            >
              {color === c && <Check size={12} />}
            </button>
          ))}
        </div>
        <button
          className="secondary-button"
          disabled={!editable || !name.trim() || creating}
          onClick={create}
        >
          <Plus size={14} /> 新建
        </button>
      </div>

      <div className="cat-columns">
        <div className="cat-col">
          <h3 className="cat-col-title">分类</h3>
          <div className="cat-chips" role="list" aria-label="分类列表">
            {categories.map((cat) => (
              <div
                className={
                  "cat-chip" +
                  (editingId === cat.id ? " editing" : "") +
                  (chipFilter === cat.id ? " selected" : "")
                }
                key={cat.id}
                role="listitem"
                tabIndex={0}
                aria-pressed={chipFilter === cat.id}
                data-tip={`只看归类到 ${cat.name} 的应用`}
                onClick={() =>
                  setChipFilter((cur) => (cur === cat.id ? null : cat.id))
                }
                onKeyDown={(e) => {
                  if (e.target !== e.currentTarget) return;
                  if (e.key !== "Enter" && e.key !== " ") return;
                  e.preventDefault();
                  setChipFilter((cur) => (cur === cat.id ? null : cat.id));
                }}
              >
                <span className="cat-swatch" style={{ background: cat.color }} />
                {editingId === cat.id ? (
                  <input
                    ref={editRef}
                    className="cat-chip-rename"
                    aria-label={`重命名 ${cat.name}`}
                    maxLength={16}
                    value={editName}
                    disabled={!editable}
                    onChange={(e) => setEditName(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") commitRename();
                      if (e.key === "Escape") setEditingId(null);
                    }}
                    onBlur={commitRename}
                  />
                ) : (
                  <span className="cat-chip-name">{cat.name}</span>
                )}
                {cat.builtin ? (
                  <span className="cat-builtin">内置</span>
                ) : (
                  <span className="cat-chip-actions">
                    <button
                      className="icon-button"
                      aria-label={`重命名分类 ${cat.name}`}
                      data-tip="重命名"
                      disabled={!editable}
                      onClick={(e) => {
                        e.stopPropagation();
                        if (!editable) return;
                        startRename(cat);
                      }}
                    >
                      <Pencil size={12} />
                    </button>
                    <button
                      className="icon-button"
                      aria-label={`删除分类 ${cat.name}`}
                      data-tip="删除分类（已归类应用会退回内置分类）"
                      disabled={!editable}
                      onClick={(e) => {
                        e.stopPropagation();
                        if (!editable) return;
                        void apply(async () => {
                          await service.deleteCategory(cat.id);
                          setChipFilter((cur) => (cur === cat.id ? null : cur));
                        });
                      }}
                    >
                      <Trash2 size={12} />
                    </button>
                  </span>
                )}
              </div>
            ))}
          </div>
        </div>

        <div className="cat-col">
          <div className="cat-col-head">
            <h3 className="cat-col-title">应用归类</h3>
            <div className="cat-search">
              <Search size={12} aria-hidden="true" />
              <input
                aria-label="搜索应用"
                placeholder="搜索…"
                value={filter}
                onChange={(e) => setFilter(e.target.value)}
              />
              {filter && (
                <button
                  className="icon-button"
                  aria-label="清除搜索"
                  onClick={() => setFilter("")}
                >
                  <X size={12} />
                </button>
              )}
            </div>
          </div>
          <div className="cat-assign">
            <div className="cat-tabs" role="tablist" aria-label="归类列表切换">
              <button
                role="tab"
                aria-selected={assignTab === "assigned"}
                className={assignTab === "assigned" ? "selected" : ""}
                onClick={() => setAssignTab("assigned")}
              >
                已归类{" "}
                <span className="cat-tab-count">
                  {chipFilter
                    ? `${filteredAssignments.length}/${assignments.length}`
                    : assignments.length}
                </span>
              </button>
              <button
                role="tab"
                aria-selected={assignTab === "other"}
                className={assignTab === "other" ? "selected" : ""}
                onClick={() => setAssignTab("other")}
              >
                No Kind <span className="cat-tab-count">{otherAssignments.length}</span>
              </button>
              <button
                role="tab"
                aria-selected={assignTab === "pending"}
                className={assignTab === "pending" ? "selected" : ""}
                onClick={() => setAssignTab("pending")}
              >
                待归类 <span className="cat-tab-count">{filteredSuggestions.length}</span>
              </button>
            </div>
            {assignTab === "other" ? (
              otherAssignments.length === 0 ? (
                <div className="cat-empty">没有匹配的内置“其它”应用。</div>
              ) : (
                <div className="cat-assign-list">
                  {otherAssignments.map((a) => (
                    <div className="cat-assign-row" key={a.app}>
                      <AppIcon
                        app={a.app}
                        icon={icons[a.app]}
                        letterClass="cat-app-icon cat-app-icon-letter"
                        letterStyle={{ background: "rgb(var(--glass-rgb) / .18)" }}
                        iconClass="cat-app-icon"
                      />
                      <span className="cat-app-name">{appName(a.app)}</span>
                      <span className="cat-tag cat-tag-muted">No Kind</span>
                      <button
                        className="icon-button cat-merge-trigger"
                        aria-label={`把 ${appName(a.app)} 合并到其它应用`}
                        data-tip="合并到其它应用（改名）"
                        disabled={!editable}
                        onClick={() => {
                          if (!editable) return;
                          setMergeFrom(a.app);
                        }}
                      >
                        <GitMerge size={12} />
                      </button>
                      <button
                        className="icon-button"
                        aria-label={`取消 ${appName(a.app)} 的其它归类`}
                        data-tip="移回待归类"
                        disabled={!editable}
                        onClick={() => {
                          if (!editable) return;
                          void apply(async () => {
                            await service.unassignApp(a.app);
                          });
                        }}
                      >
                        <X size={12} />
                      </button>
                    </div>
                  ))}
                </div>
              )
            ) : assignTab === "pending" && filteredSuggestions.length === 0 ? (
              <div className="cat-empty">所有已知应用都已归类。</div>
            ) : assignTab === "pending" ? (
              <div className="cat-assign-list">
                {filteredSuggestions.slice(0, 40).map((app) => (
                  <div className="cat-assign-row" key={app}>
                    <AppIcon
                      app={app}
                      icon={icons[app]}
                      letterClass="cat-app-icon cat-app-icon-letter"
                      letterStyle={{ background: "rgb(var(--glass-rgb) / .18)" }}
                      iconClass="cat-app-icon"
                    />
                    <span className="cat-app-name">{appName(app)}</span>
                    <button
                      className="icon-button cat-merge-trigger"
                      aria-label={`把 ${appName(app)} 合并到其它应用`}
                      data-tip="合并到其它应用（改名）"
                      disabled={!editable}
                      onClick={() => {
                        if (!editable) return;
                        setMergeFrom(app);
                      }}
                    >
                      <GitMerge size={12} />
                    </button>
                    <button
                      className="cat-other-button"
                      aria-label={`把 ${appName(app)} 添加到其它`}
                      data-tip="添加到内置「其它」分类（No Kind）"
                      disabled={!editable}
                      onClick={() => assignToOther(app)}
                    >
                      添加到其它
                    </button>
                    {editable ? (
                      <DropdownSelect
                        ariaLabel={`将 ${app} 归类到`}
                        value=""
                        options={[
                          { value: "", label: "归类到…" },
                          // The builtin "other" bucket has its own button; leave
                          // it out here so both paths cannot diverge.
                          ...categories
                            .filter((c) => c.id !== OTHER_CATEGORY_ID)
                            .map((c) => ({
                              value: c.id,
                              label: c.name,
                            })),
                        ]}
                        onChange={(id) => {
                          if (!editable || !id) return;
                          void apply(async () => {
                            await service.assignAppCategory(app, id);
                            setAssignments((prev) => [
                              ...prev,
                              { app, category: id },
                            ]);
                          });
                        }}
                      />
                    ) : (
                      <button
                        type="button"
                        className="app-sort-trigger"
                        aria-label={`将 ${app} 归类到`}
                        disabled
                      >
                        归类到…
                      </button>
                    )}
                  </div>
                ))}
              </div>
            ) : null}
            {assignTab === "assigned" ? (
              filteredAssignments.length === 0 ? (
                <div className="cat-empty">
                  {chipFilter
                    ? "该分类下还没有已归类应用。"  // filtered
                    : "还没有归类任何应用。"}
                </div>
              ) : (
              <div className="cat-assign-list">
                {filteredAssignments.map((a) => (
                  <div className="cat-assign-row" key={a.app}>
                    <AppIcon
                      app={a.app}
                      icon={icons[a.app]}
                      letterClass="cat-app-icon cat-app-icon-letter"
                      letterStyle={{ background: "rgb(var(--glass-rgb) / .18)" }}
                      iconClass="cat-app-icon"
                    />
                    <span className="cat-app-name">{appName(a.app)}</span>
                    <span
                      className="cat-tag"
                      style={{
                        color: catById.get(a.category)?.color ?? "#94a3b8",
                        borderColor: catById.get(a.category)?.color ?? "#94a3b8",
                      }}
                    >
                      {catById.get(a.category)?.name ?? a.category}
                    </span>
                    <button
                      className="icon-button cat-merge-trigger"
                      aria-label={`把 ${appName(a.app)} 合并到其它应用`}
                      data-tip="合并到其它应用（改名）"
                      disabled={!editable}
                      onClick={() => {
                        if (!editable) return;
                        setMergeFrom(a.app);
                      }}
                    >
                      <GitMerge size={12} />
                    </button>
                    <button
                      className="icon-button"
                      aria-label={`取消 ${appName(a.app)} 的归类`}
                      disabled={!editable}
                      onClick={() => {
                        if (!editable) return;
                        void apply(async () => {
                          await service.unassignApp(a.app);
                          setAssignments((prev) =>
                            prev.filter((x) => x.app !== a.app),
                          );
                        });
                      }}
                    >
                      <X size={12} />
                    </button>
                  </div>
                ))}
              </div>
              )
            ) : null}
          </div>
        </div>
      </div>
      {mergeFrom && (
        <div className="cat-merge-bar" role="group" aria-label="合并应用到其它应用">
          <GitMerge size={13} />
          <span className="cat-merge-source">合并「{appName(mergeFrom)}」到</span>
          {editable ? (
            <DropdownSelect
              ariaLabel={`把 ${appName(mergeFrom)} 合并到`}
              value=""
              triggerLabel="选择目标应用…"
              searchable
              searchPlaceholder="搜索目标应用…"
              options={mergeTargets.map((app) => ({
                value: app,
                label: appName(app),
              }))}
              onChange={(to) => commitMerge(mergeFrom, to)}
            />
          ) : (
            <button type="button" className="app-sort-trigger" disabled>
              选择目标应用…
            </button>
          )}
          <button
            className="icon-button"
            aria-label="取消合并"
            onClick={() => setMergeFrom(null)}
          >
            <X size={12} />
          </button>
        </div>
      )}
      {loading && <div className="cat-loading">加载中…</div>}
    </div>
  );
}
