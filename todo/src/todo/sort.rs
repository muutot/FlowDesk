use super::*;

/// Open items first by due date (undated last), then by priority, then age.
/// Finished items after, newest finish first.
pub(super) fn sort_items(items: &mut [TodoItem]) {
    // Sub-items are stored flat with their parent id, but their deliberate
    // order must survive every save. Sort the top-level group by manual slots
    // when set (active rows only) and otherwise in view order, and each sibling
    // group in `sort_order`, then emit every parent directly before its
    // descendants (depth first). Building the order explicitly instead of
    // comparing pairs keeps the relation transitive: ordering a same-parent
    // pair by `sort_order` but a cross-parent pair by view order can form
    // cycles (a < b < c < a), which makes Rust's sort panic and abort the
    // process. Rows whose parent is missing from this slice (`list_active` and
    // friends drop finished rows) or whose parent links form a loop are treated
    // as roots so every row is emitted exactly once.
    let len = items.len();
    if len < 2 {
        return;
    }
    let mut by_id: HashMap<&str, usize> = HashMap::with_capacity(len);
    for (index, item) in items.iter().enumerate() {
        // First row wins on a duplicate id so a hand-edited file cannot point
        // two rows at each other through the same id.
        by_id.entry(item.id.as_str()).or_insert(index);
    }
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); len];
    let mut roots: Vec<usize> = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let parent = item
            .parent_id
            .as_deref()
            .and_then(|parent_id| by_id.get(parent_id).copied())
            .filter(|&parent| parent != index);
        match parent {
            Some(parent) => children[parent].push(index),
            None => roots.push(index),
        }
    }
    // Both comparators end on the row's own position, so rows that tie on
    // every visible field (duplicate ids in a hand-edited file) still have a
    // strict total order.
    let view = |a: usize, b: usize| compare_todo_view(&items[a], &items[b]).then_with(|| a.cmp(&b));
    // Active roots honor a manual order when one was saved; rows without a
    // slot, finished roots and rows promoted from a broken parent chain keep
    // the view order. Active roots always sort before finished ones, so a
    // mixed full-list slice stays a strict total order (comparing slots only
    // inside the active group avoids cycles) while the completed/archived
    // views keep their newest-first order.
    let root_slot = |index: usize| {
        if items[index].parent_id.is_none() {
            items[index].sort_order.unwrap_or(usize::MAX)
        } else {
            usize::MAX
        }
    };
    let active = |index: usize| !items[index].done && !items[index].archived;
    roots.sort_by(|&a, &b| match (active(a), active(b)) {
        (true, true) => root_slot(a).cmp(&root_slot(b)).then_with(|| view(a, b)),
        (false, false) => view(a, b),
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
    });
    for siblings in children.iter_mut() {
        siblings.sort_by(|&a, &b| {
            let a_order = items[a].sort_order.unwrap_or(usize::MAX);
            let b_order = items[b].sort_order.unwrap_or(usize::MAX);
            a_order.cmp(&b_order).then_with(|| view(a, b))
        });
    }

    fn emit(
        start: usize,
        children: &[Vec<usize>],
        emitted: &mut [bool],
        order: &mut Vec<usize>,
    ) {
        // Iterative descent: a hand-edited file may nest deeper than the UI cap.
        let mut stack = vec![start];
        while let Some(index) = stack.pop() {
            if emitted[index] {
                continue;
            }
            emitted[index] = true;
            order.push(index);
            for &child in children[index].iter().rev() {
                if !emitted[child] {
                    stack.push(child);
                }
            }
        }
    }

    let mut order: Vec<usize> = Vec::with_capacity(len);
    let mut emitted = vec![false; len];
    for &root in &roots {
        emit(root, &children, &mut emitted, &mut order);
    }
    // Rows left over sit only inside a parent loop (a hand-edited file still
    // opens for inspection): promote the first remaining row of each loop to a
    // root so every row is emitted exactly once.
    let mut leftovers: Vec<usize> = (0..len).filter(|&index| !emitted[index]).collect();
    leftovers.sort_by(|&a, &b| view(a, b));
    for index in leftovers {
        if !emitted[index] {
            emit(index, &children, &mut emitted, &mut order);
        }
    }

    // Reorder in place: `order[position]` is the original index that belongs at
    // `position`. Each position is fixed with at most one swap.
    let mut current: Vec<usize> = (0..len).collect();
    let mut position_of: Vec<usize> = (0..len).collect();
    for position in 0..len {
        let wanted = order[position];
        let from = position_of[wanted];
        if from == position {
            continue;
        }
        items.swap(position, from);
        let moved = current[position];
        current.swap(position, from);
        position_of[wanted] = position;
        position_of[moved] = from;
    }
}

pub(super) fn compare_todo_view(a: &TodoItem, b: &TodoItem) -> Ordering {
    match (a.done, b.done) {
        (false, false) => match (&a.due_date, &b.due_date) {
            (Some(a_due), Some(b_due)) => a_due
                .cmp(b_due)
                .then_with(|| b.priority.cmp(&a.priority))
                .then_with(|| a.created_at.cmp(&b.created_at))
                .then_with(|| a.id.cmp(&b.id)),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => b
                .priority
                .cmp(&a.priority)
                .then_with(|| a.created_at.cmp(&b.created_at))
                .then_with(|| a.id.cmp(&b.id)),
        },
        (true, true) => match (&a.done_at, &b.done_at) {
            (Some(a_done), Some(b_done)) => b_done.cmp(a_done).then_with(|| a.id.cmp(&b.id)),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => a.id.cmp(&b.id),
        },
        (false, true) => Ordering::Less,
        (true, false) => Ordering::Greater,
    }
}
