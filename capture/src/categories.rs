//! User-defined application categories for foreground screen time.
//!
//! Performance contract: `categorize()` in `foreground_time` is called on every
//! 30s seal and once per app on every report build. This module keeps an
//! in-memory `exe (lowercase) -> category_id` index so a lookup is one hash,
//! never a table scan or a string-rule pass. The index is loaded once when the
//! store opens and refreshed only on CRUD (rare, user-driven).
//!
//! Storage lives in the same `foreground.sqlite` as the usage buckets:
//!   * `custom_categories(id TEXT PK, name TEXT, color TEXT, sort_order INT)`
//!   * `app_category(process_name TEXT PK, category_id TEXT)`
//! Only the process basename is stored — never a full path, window title or URL.

use std::collections::HashMap;
use std::sync::RwLock;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

fn normalize_app(app: &str) -> Result<String, String> {
    let app = app.trim().to_ascii_lowercase();
    if app.is_empty() || app.len() > 160 {
        Err("进程名不能为空或过长".into())
    } else {
        Ok(app)
    }
}

/// Validate and trim two app names for a rename merge.
pub(crate) fn validate_merge_names(from: &str, to: &str) -> Result<(String, String), String> {
    let from = from.trim();
    let to = to.trim();
    if from.is_empty() || from.len() > 160 || to.is_empty() || to.len() > 160 {
        return Err("进程名不能为空或过长".into());
    }
    if from.eq_ignore_ascii_case(to) {
        return Err("不能合并到自身".into());
    }
    Ok((from.to_string(), to.to_string()))
}

/// A user-visible category. `id` is a stable short slug (`work`, `focus`, ...).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategoryDef {
    pub id: String,
    pub name: String,
    pub color: String,
    #[serde(default)]
    pub sort_order: i64,
    /// Builtin categories ship with the app and cannot be deleted.
    #[serde(default)]
    pub builtin: bool,
}

/// The builtin categories used by `foreground_time::categorize` name rules.
/// Kept here as the single source of truth for ids/names/colors so the UI can
/// list them; the name->id mapping itself stays in `foreground_time` (hot path).
pub const BUILTIN_CATEGORIES: &[(&str, &str, &str)] = &[
    ("code", "开发", "#a78bfa"),
    ("browse", "浏览", "#60a5fa"),
    ("office", "办公", "#fbbf24"),
    ("talk", "沟通", "#34d399"),
    ("design", "设计", "#fb7185"),
    ("video", "影音", "#c084fc"),
    ("game", "游戏", "#f472b6"),
    ("other", "其它", "#94a3b8"),
];

#[derive(Clone, Debug, Default, Deserialize)]
pub struct CategoryInput {
    pub id: String,
    pub name: String,
    pub color: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct CategoryPatch {
    pub name: Option<String>,
    pub color: Option<String>,
}

/// User assignment of one process to one category.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppAssignment {
    pub process_name: String,
    pub category_id: String,
}

/// Persisted category definitions + the in-memory lookup index.
pub struct CategoryStore {
    conn: std::sync::Mutex<Connection>,
    /// lowercase process basename -> category id. O(1) read on the hot path.
    index: RwLock<HashMap<String, String>>,
}

impl CategoryStore {
    /// Open (or create) the category tables on an existing foreground SQLite
    /// connection clone. The caller owns the connection; we take a separate
    /// handle so category CRUD never contends with the sampler's write lock.
    pub fn open(conn: Connection) -> Result<Self, String> {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS custom_categories (
                 id TEXT PRIMARY KEY,
                 name TEXT NOT NULL,
                 color TEXT NOT NULL,
                 sort_order INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS app_category (
                 process_name TEXT PRIMARY KEY,
                 category_id TEXT NOT NULL
             );",
        )
        .map_err(|e| e.to_string())?;
        let mut store = Self {
            conn: std::sync::Mutex::new(conn),
            index: RwLock::new(HashMap::new()),
        };
        store.reload()?;
        Ok(store)
    }

    /// Reload the in-memory index from `app_category`. Called at open and after
    /// every assignment mutation; each call is one small table scan (tens of
    /// rows), never on the report hot path.
    fn reload(&mut self) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare("SELECT process_name, category_id FROM app_category")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        drop(stmt);
        drop(conn);
        let mut index = self.index.write().unwrap();
        index.clear();
        for (app, category_id) in rows {
            index.insert(app.to_ascii_lowercase(), category_id);
        }
        Ok(())
    }

    /// O(1) user override lookup. Returns None when the app has no custom
    /// assignment; the caller then falls back to the builtin name rules.
    pub fn category_of(&self, app: &str) -> Option<String> {
        self.index
            .read()
            .unwrap()
            .get(&app.to_ascii_lowercase())
            .cloned()
    }

    pub fn list_categories(&self) -> Result<Vec<CategoryDef>, String> {
        let mut out: Vec<CategoryDef> = BUILTIN_CATEGORIES
            .iter()
            .enumerate()
            .map(|(i, (id, name, color))| CategoryDef {
                id: (*id).to_string(),
                name: (*name).to_string(),
                color: (*color).to_string(),
                sort_order: i as i64,
                builtin: true,
            })
            .collect();
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT id, name, color, sort_order FROM custom_categories
                 ORDER BY sort_order, id",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(CategoryDef {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    color: r.get(2)?,
                    sort_order: r.get(3)?,
                    builtin: false,
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        out.extend(rows);
        Ok(out)
    }

    pub fn create_category(&self, input: CategoryInput) -> Result<CategoryDef, String> {
        let id = input.id.trim().to_ascii_lowercase();
        if id.is_empty() || id.len() > 32 || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            return Err("分类 ID 只能含字母、数字、下划线或连字符（1-32 位）".into());
        }
        let name = input.name.trim();
        if name.is_empty() || name.chars().count() > 16 {
            return Err("分类名称需为 1-16 个字符".into());
        }
        if BUILTIN_CATEGORIES.iter().any(|(builtin, _, _)| *builtin == id.as_str()) {
            return Err("该 ID 是内置分类，不能覆盖".into());
        }
        let color = normalize_color(&input.color)?;
        let conn = self.conn.lock().unwrap();
        let order: i64 = conn
            .query_row(
                "SELECT COALESCE(MAX(sort_order), 0) + 1 FROM custom_categories",
                [],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO custom_categories(id, name, color, sort_order) VALUES(?1,?2,?3,?4)",
            params![id, name, color, order],
        )
        .map_err(|e| format!("创建分类失败：{}", e))?;
        Ok(CategoryDef {
            id,
            name: name.to_string(),
            color,
            sort_order: order,
            builtin: false,
        })
    }

    pub fn update_category(&self, id: &str, patch: CategoryPatch) -> Result<(), String> {
        if BUILTIN_CATEGORIES.iter().any(|(builtin, _, _)| *builtin == id) {
            return Err("内置分类不能修改".into());
        }
        let conn = self.conn.lock().unwrap();
        let exists: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM custom_categories WHERE id=?1)",
                params![id],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        if !exists {
            return Err("分类不存在".into());
        }
        if let Some(name) = patch.name.as_deref() {
            let name = name.trim();
            if name.is_empty() || name.chars().count() > 16 {
                return Err("分类名称需为 1-16 个字符".into());
            }
            conn.execute(
                "UPDATE custom_categories SET name=?2 WHERE id=?1",
                params![id, name],
            )
            .map_err(|e| e.to_string())?;
        }
        if let Some(color) = patch.color.as_deref() {
            let color = normalize_color(color)?;
            conn.execute(
                "UPDATE custom_categories SET color=?2 WHERE id=?1",
                params![id, color],
            )
            .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn delete_category(&self, id: &str) -> Result<(), String> {
        if BUILTIN_CATEGORIES.iter().any(|(builtin, _, _)| *builtin == id) {
            return Err("内置分类不能删除".into());
        }
        let conn = self.conn.lock().unwrap();
        // Assignments pointing at a deleted category fall back to builtin rules.
        conn.execute(
            "DELETE FROM app_category WHERE category_id=?1",
            params![id],
        )
        .map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM custom_categories WHERE id=?1", params![id])
            .map_err(|e| e.to_string())?;
        drop(conn);
        self.reload_mut()
    }

    /// Reload via &self (index is RwLock; the DB scan uses a short Mutex lock).
    fn reload_mut(&self) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare("SELECT process_name, category_id FROM app_category")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        drop(stmt);
        drop(conn);
        let mut index = self.index.write().unwrap();
        index.clear();
        for (app, category_id) in rows {
            index.insert(app.to_ascii_lowercase(), category_id);
        }
        Ok(())
    }

    pub fn assign_app(&self, app: &str, category_id: &str) -> Result<(), String> {
        // Normalize to lowercase so the DB row and the in-memory index
        // (keyed by lowercase) never diverge: assigning "Code.exe" and
        // "code.exe" must be one row, and unassigning either variant must
        // not delete the other's mapping.
        let app = normalize_app(app)?;
        let conn = self.conn.lock().unwrap();
        let is_builtin = BUILTIN_CATEGORIES
            .iter()
            .any(|(builtin, _, _)| *builtin == category_id);
        let exists: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM custom_categories WHERE id=?1)",
                params![category_id],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        if !is_builtin && !exists {
            return Err("分类不存在".into());
        }
        conn.execute(
            "INSERT INTO app_category(process_name, category_id) VALUES(?1,?2)
             ON CONFLICT(process_name) DO UPDATE SET category_id=excluded.category_id",
            params![app, category_id],
        )
        .map_err(|e| e.to_string())?;
        drop(conn);
        let mut index = self.index.write().unwrap();
        index.insert(app.to_ascii_lowercase(), category_id.to_string());
        Ok(())
    }

    pub fn unassign_app(&self, app: &str) -> Result<(), String> {
        // Same normalization as `assign_app`, and a case-insensitive match so
        // rows written before normalization existed are removed too. Deleting
        // the raw name would leave the row behind while the index entry
        // disappears, and the next start would resurrect the assignment.
        let app = normalize_app(app)?;
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "DELETE FROM app_category WHERE process_name=?1 COLLATE NOCASE",
            params![app],
        )
        .map_err(|e| e.to_string())?;
        drop(conn);
        self.index.write().unwrap().remove(&app);
        Ok(())
    }

    /// Move the category assignment in a caller-owned transaction so the
    /// caller can commit usage buckets and the mapping atomically. Returns the
    /// assignment carried to the target, if any.
    pub(crate) fn merge_app_in_tx(
        tx: &rusqlite::Transaction<'_>,
        from: &str,
        to: &str,
    ) -> Result<Option<String>, String> {
        let mut stmt = tx
            .prepare("SELECT category_id FROM app_category WHERE process_name=?1 COLLATE NOCASE")
            .map_err(|e| e.to_string())?;
        let target_category = stmt
            .query_row(params![to], |r| r.get::<_, String>(0))
            .optional()
            .map_err(|e| e.to_string())?;
        let source_category = stmt
            .query_row(params![from], |r| r.get::<_, String>(0))
            .optional()
            .map_err(|e| e.to_string())?;
        drop(stmt);
        // Prefer the target's existing classification; otherwise carry the
        // source's assignment across the rename instead of dropping it.
        let moved_category = target_category.or(source_category);
        tx.execute(
            "DELETE FROM app_category WHERE process_name=?1 COLLATE NOCASE",
            params![from],
        )
        .map_err(|e| e.to_string())?;
        if let Some(category_id) = &moved_category {
            tx.execute(
                "INSERT INTO app_category(process_name, category_id) VALUES(?1,?2)
                 ON CONFLICT(process_name) DO UPDATE SET category_id=excluded.category_id",
                params![to, category_id],
            )
            .map_err(|e| e.to_string())?;
        }
        Ok(moved_category)
    }

    /// Keep the in-memory index in sync after `merge_app_in_tx` commits.
    pub(crate) fn apply_merged_index(&self, from: &str, to: &str, moved_category: Option<&str>) {
        let mut index = self.index.write().unwrap();
        if let Some(category_id) = moved_category {
            index.insert(to.to_ascii_lowercase(), category_id.to_string());
        }
        index.remove(&from.to_ascii_lowercase());
    }

    /// Redirect a renamed app to an existing identity in the category index.
    /// Usage history is rewritten separately; this keeps future samples
    /// (and any assignment on the old name) under the target's category.
    pub fn merge_app(&self, from: &str, to: &str) -> Result<(), String> {
        let (from, to) = validate_merge_names(from, to)?;
        let from = from.to_ascii_lowercase();
        let to = to.to_ascii_lowercase();
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let moved_category = Self::merge_app_in_tx(&tx, &from, &to)?;
        tx.commit().map_err(|e| e.to_string())?;
        drop(conn);
        self.apply_merged_index(&from, &to, moved_category.as_deref());
        Ok(())
    }

    /// Validate and normalize custom categories and assignments without
    /// touching the store. Complete-archive preview uses this before any
    /// maintenance or restore point starts.
    pub fn validate_replace_all(
        categories: &[CategoryDef],
        assignments: &[AppAssignment],
    ) -> Result<(Vec<CategoryDef>, Vec<AppAssignment>), String> {
        let mut clean_categories: Vec<CategoryDef> = Vec::new();
        let mut seen_ids = std::collections::HashSet::new();
        for category in categories {
            let id = category.id.trim().to_ascii_lowercase();
            if id.is_empty()
                || id.len() > 32
                || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            {
                return Err("分类 ID 只能含字母、数字、下划线或连字符（1-32 位）".into());
            }
            if BUILTIN_CATEGORIES.iter().any(|(builtin, _, _)| *builtin == id) {
                return Err("内置分类不能作为自定义分类恢复".into());
            }
            let name = category.name.trim();
            if name.is_empty() || name.chars().count() > 16 {
                return Err("分类名称需为 1-16 个字符".into());
            }
            let color = normalize_color(&category.color)?;
            if !seen_ids.insert(id.clone()) {
                return Err("分类 ID 重复".into());
            }
            clean_categories.push(CategoryDef {
                id,
                name: name.to_string(),
                color,
                sort_order: category.sort_order,
                builtin: false,
            });
        }
        let mut clean_assignments: Vec<AppAssignment> = Vec::new();
        let mut seen_apps = std::collections::HashSet::new();
        for assignment in assignments {
            let app = normalize_app(&assignment.process_name)?;
            let category_id = assignment.category_id.trim();
            let builtin = BUILTIN_CATEGORIES
                .iter()
                .any(|(id, _, _)| *id == category_id);
            if !builtin && !seen_ids.contains(category_id) {
                return Err("分类分配引用了不存在的分类".into());
            }
            if !seen_apps.insert(app.clone()) {
                return Err("分类分配存在重复应用".into());
            }
            clean_assignments.push(AppAssignment {
                process_name: app,
                category_id: category_id.to_string(),
            });
        }
        Ok((clean_categories, clean_assignments))
    }

    /// Replace all custom category definitions and app assignments in one
    /// transaction, then refresh the in-memory lookup index. Used by complete
    /// local archive restore so categories travel with foreground history.
    pub fn replace_all(
        &self,
        categories: &[CategoryDef],
        assignments: &[AppAssignment],
    ) -> Result<(), String> {
        let (clean_categories, clean_assignments) =
            Self::validate_replace_all(categories, assignments)?;
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM custom_categories", [])
            .map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM app_category", [])
            .map_err(|e| e.to_string())?;
        for (index, category) in clean_categories.iter().enumerate() {
            let order = if category.sort_order == 0 && index > 0 {
                index as i64
            } else {
                category.sort_order
            };
            tx.execute(
                "INSERT INTO custom_categories(id, name, color, sort_order) VALUES(?1,?2,?3,?4)",
                params![category.id, category.name, category.color, order],
            )
            .map_err(|e| format!("恢复分类失败：{e}"))?;
        }
        for assignment in &clean_assignments {
            tx.execute(
                "INSERT INTO app_category(process_name, category_id) VALUES(?1,?2)",
                params![assignment.process_name, assignment.category_id],
            )
            .map_err(|e| format!("恢复分类分配失败：{e}"))?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        drop(conn);
        self.reload_mut()
    }

    pub fn list_assignments(&self) -> Result<Vec<AppAssignment>, String> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare("SELECT process_name, category_id FROM app_category ORDER BY process_name")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(AppAssignment {
                    process_name: r.get(0)?,
                    category_id: r.get(1)?,
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        Ok(rows)
    }

    /// Apps seen in `daily_usage` that have no custom assignment — feeds the
    /// "to classify" list. `days` is accepted for call-site symmetry but not
    /// applied: all-time is deliberate, so an app stays classifiable in a week
    /// it was never used. The join folds case because assignments are stored
    /// lowercase while usage rows carry the exe name as the OS reports it.
    pub fn list_unclassified_apps(&self, days: i64) -> Result<Vec<String>, String> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT DISTINCT d.process_name FROM daily_usage d
                 LEFT JOIN app_category a ON a.process_name = d.process_name COLLATE NOCASE
                 WHERE a.process_name IS NULL
                 ORDER BY d.process_name",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        let _ = days;
        Ok(rows)
    }
}

/// Accept `#rrggbb` (case-insensitive) only, normalized to lowercase.
fn normalize_color(color: &str) -> Result<String, String> {
    let c = color.trim();
    if c.len() != 7
        || !c.starts_with('#')
        || !c[1..].chars().all(|ch| ch.is_ascii_hexdigit())
    {
        return Err("颜色需为 #RRGGBB 格式".into());
    }
    Ok(c.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> CategoryStore {
        CategoryStore::open(Connection::open_in_memory().unwrap()).unwrap()
    }

    #[test]
    fn crud_and_index_stay_in_sync() {
        let s = store();
        s.create_category(CategoryInput {
            id: "work".into(),
            name: "工作".into(),
            color: "#a78bfa".into(),
        })
        .unwrap();
        assert_eq!(s.list_categories().unwrap().len(), 9); // 8 builtin + 1 custom
        s.assign_app("Code.exe", "work").unwrap();
        // Index is case-insensitive on the exe basename.
        assert_eq!(s.category_of("code.EXE").as_deref(), Some("work"));
        s.unassign_app("Code.exe").unwrap();
        assert_eq!(s.category_of("Code.exe"), None);
        assert!(
            s.list_assignments().unwrap().is_empty(),
            "内存索引和数据库行必须一起消失"
        );
        s.delete_category("work").unwrap();
        assert_eq!(s.list_categories().unwrap().len(), 8); // builtins remain
    }

    #[test]
    fn unassign_removes_rows_written_before_normalization() {
        let s = store();
        s.create_category(CategoryInput {
            id: "work".into(),
            name: "工作".into(),
            color: "#a78bfa".into(),
        })
        .unwrap();
        // A row from before assign_app started lowercasing names.
        s.conn
            .lock()
            .unwrap()
            .execute(
                "INSERT INTO app_category(process_name, category_id) VALUES('Legacy.EXE','work')",
                [],
            )
            .unwrap();
        s.reload_mut().unwrap();
        assert_eq!(s.category_of("legacy.exe").as_deref(), Some("work"));
        s.unassign_app("legacy.exe").unwrap();
        assert!(s.list_assignments().unwrap().is_empty());
        assert_eq!(s.category_of("Legacy.EXE"), None);
    }

    #[test]
    fn merge_app_redirects_category_mapping() {
        let s = store();
        s.assign_app("Old Tool.exe", "work").unwrap_or_else(|_| {
            s.create_category(CategoryInput {
                id: "work".into(),
                name: "工作".into(),
                color: "#a78bfa".into(),
            })
            .unwrap();
            s.assign_app("Old Tool.exe", "work").unwrap();
        });
        s.assign_app("new tool.exe", "browse").unwrap();
        s.merge_app("OLD TOOL.EXE", "New Tool.exe").unwrap();
        assert_eq!(s.category_of("old tool.exe"), None);
        assert_eq!(s.category_of("New Tool.exe").as_deref(), Some("browse"));
        assert_eq!(s.list_assignments().unwrap().len(), 1);
        assert!(s.merge_app("New Tool.exe", "new tool.exe").is_err());
    }

    #[test]
    fn merge_app_moves_source_category_when_target_has_none() {
        let s = store();
        s.assign_app("Old Tool.exe", "work").unwrap_or_else(|_| {
            s.create_category(CategoryInput {
                id: "work".into(),
                name: "工作".into(),
                color: "#a78bfa".into(),
            })
            .unwrap();
            s.assign_app("Old Tool.exe", "work").unwrap();
        });
        s.merge_app("OLD TOOL.EXE", "New Tool.exe").unwrap();
        assert_eq!(s.category_of("old tool.exe"), None);
        assert_eq!(s.category_of("New Tool.exe").as_deref(), Some("work"));
    }

    #[test]
    fn assigned_apps_are_not_listed_as_unclassified() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE daily_usage (
                 local_date TEXT NOT NULL, process_name TEXT NOT NULL,
                 seconds INTEGER NOT NULL, PRIMARY KEY(local_date, process_name)
             ) WITHOUT ROWID;",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO daily_usage VALUES ('2026-12-10','Code.exe',600)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO daily_usage VALUES ('2026-12-10','notepad.exe',60)",
            [],
        )
        .unwrap();
        let s = CategoryStore::open(conn).unwrap();
        s.create_category(CategoryInput {
            id: "work".into(),
            name: "工作".into(),
            color: "#a78bfa".into(),
        })
        .unwrap();
        s.assign_app("Code.exe", "work").unwrap();
        assert_eq!(s.list_unclassified_apps(7).unwrap(), ["notepad.exe"]);
        s.unassign_app("Code.exe").unwrap();
        assert_eq!(
            s.list_unclassified_apps(7).unwrap(),
            ["Code.exe", "notepad.exe"]
        );
    }

    #[test]
    fn assign_to_builtin_other_clears_unclassified() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE daily_usage (
                 local_date TEXT NOT NULL, process_name TEXT NOT NULL,
                 seconds INTEGER NOT NULL, PRIMARY KEY(local_date, process_name)
             ) WITHOUT ROWID;",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO daily_usage VALUES ('2026-12-10','Ghost.exe',60)",
            [],
        )
        .unwrap();
        let s = CategoryStore::open(conn).unwrap();
        assert_eq!(s.list_unclassified_apps(7).unwrap(), ["Ghost.exe"]);
        s.assign_app("Ghost.exe", "other").unwrap();
        // 内置 other 走的是 builtin 分支，不需要 custom_categories 行。
        assert_eq!(s.category_of("ghost.EXE").as_deref(), Some("other"));
        assert!(s.list_unclassified_apps(7).unwrap().is_empty());
        let assignments = s.list_assignments().unwrap();
        assert_eq!(assignments.len(), 1);
        assert_eq!(assignments[0].category_id, "other");
    }

    #[test]
    fn invalid_inputs_are_rejected() {
        let s = store();
        assert!(s
            .create_category(CategoryInput {
                id: "bad id!".into(),
                name: "x".into(),
                color: "#ffffff".into(),
            })
            .is_err());
        assert!(s
            .create_category(CategoryInput {
                id: "ok".into(),
                name: "x".into(),
                color: "red".into(),
            })
            .is_err());
        assert!(s.assign_app("a.exe", "missing").is_err());
    }

    #[test]
    fn delete_category_clears_assignments() {
        let s = store();
        for id in ["a", "b"] {
            s.create_category(CategoryInput {
                id: id.into(),
                name: id.into(),
                color: "#123456".into(),
            })
            .unwrap();
        }
        s.assign_app("x.exe", "a").unwrap();
        s.delete_category("a").unwrap();
        assert_eq!(s.category_of("x.exe"), None);
        assert_eq!(s.list_categories().unwrap().len(), 9); // 8 builtin + 1 custom
    }
}
