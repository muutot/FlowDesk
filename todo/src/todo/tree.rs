use super::*;

/// Parent links and id lookup indexed once from one list snapshot. Tree walks
/// use `children_of` instead of scanning the whole table per node, so
/// completion, reparenting and deletion stay linear in the affected subtree.
pub(super) struct TodoIndex<'a> {
    pub(super) items: &'a [TodoItem],
    pub(super) by_id: HashMap<&'a str, usize>,
    pub(super) children: HashMap<&'a str, Vec<usize>>,
}

impl<'a> TodoIndex<'a> {
pub(super)     fn new(items: &'a [TodoItem]) -> Self {
        let mut by_id = HashMap::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            // First row wins on a duplicate id, matching `iter().find`.
            by_id.entry(item.id.as_str()).or_insert(index);
        }
        let mut children: HashMap<&'a str, Vec<usize>> = HashMap::new();
        for (index, item) in items.iter().enumerate() {
            if let Some(parent) = item.parent_id.as_deref() {
                children.entry(parent).or_default().push(index);
            }
        }
        Self { items, by_id, children }
    }

pub(super)     fn find(&self, id: &str) -> Option<usize> {
        self.by_id.get(id).copied()
    }

    /// Direct children in table order; a parent absent from the table has none.
pub(super)     fn children_of(&self, id: &str) -> &[usize] {
        match self.children.get(id) {
            Some(children) => children,
            None => &[],
        }
    }

    /// Every id below `id` in the forest, nearest level first. Cycle-safe so a
    /// hand-edited parent loop cannot make completion or deletion run forever.
pub(super)     fn descendant_ids(&self, id: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut frontier = vec![id.to_string()];
        let mut seen: HashSet<String> = HashSet::new();
        seen.insert(id.to_string());
        let mut cursor = 0;
        while cursor < frontier.len() {
            let parent = frontier[cursor].clone();
            cursor += 1;
            for &child_index in self.children_of(&parent) {
                let child = &self.items[child_index];
                if seen.insert(child.id.clone()) {
                    out.push(child.id.clone());
                    frontier.push(child.id.clone());
                }
            }
        }
        out
    }

    /// Deepest level inside the subtree rooted at `id`, counting `id` itself as
    /// 1. Cycle-safe so a hand-edited parent loop cannot make a reparent check
    /// spin.
pub(super)     fn subtree_height(&self, id: &str) -> usize {
        if self.find(id).is_none() {
            return 0;
        }
        let mut height = 0;
        let mut frontier = vec![(id.to_string(), 1usize)];
        let mut seen: HashSet<String> = HashSet::new();
        let mut cursor = 0;
        while cursor < frontier.len() {
            let (node, depth) = frontier[cursor].clone();
            cursor += 1;
            if !seen.insert(node.clone()) {
                continue;
            }
            height = height.max(depth);
            for &child_index in self.children_of(&node) {
                frontier.push((self.items[child_index].id.clone(), depth + 1));
            }
        }
        height
    }

    /// 1-based level of `id`, counting a top-level row as level 1. A missing row
    /// is `ERR_MISSING_PARENT` and a parent loop is `ERR_CYCLE`. A dangling link
    /// further up the chain counts only what exists; `check_limits` rejects the
    /// missing parent on the next validated write.
pub(super)     fn item_depth(&self, id: &str) -> Result<usize, String> {
        let mut seen: HashSet<&str> = HashSet::new();
        let mut current = Some(id);
        let mut depth = 0;
        while let Some(node) = current {
            if !seen.insert(node) {
                return Err(ERR_CYCLE.to_string());
            }
            let Some(index) = self.find(node) else {
                if depth == 0 {
                    return Err(ERR_MISSING_PARENT.to_string());
                }
                return Ok(depth);
            };
            let item = &self.items[index];
            depth += 1;
            current = item.parent_id.as_deref();
        }
        Ok(depth)
    }
}

/// Clear rows whose parent was just removed from the surviving list: they
/// become top-level rows with no sort slot, so a later limit check never
/// rejects the whole list as "父待办不存在".
pub(super) fn promote_orphans(items: &mut [TodoItem]) {
    let dangling: Vec<bool> = {
        let alive: HashSet<&str> = items.iter().map(|item| item.id.as_str()).collect();
        items
            .iter()
            .map(|item| {
                item.parent_id
                    .as_deref()
                    .is_some_and(|parent| !alive.contains(parent))
            })
            .collect()
    };
    for (item, dangling) in items.iter_mut().zip(dangling) {
        if dangling {
            item.parent_id = None;
            item.sort_order = None;
        }
    }
}
