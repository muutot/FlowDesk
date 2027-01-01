use super::*;

/// The reminder loop body. Kept separate from spawning so this crate stays free
/// of any framework dependency (it is a plain library), and so a caller that
/// has no reactor in scope can decide how to start it: `tokio::spawn` panics
/// outside a runtime context, which is exactly Tauri's synchronous `setup`.
///
/// The loop re-reads both lists, persisted snoozes and the settings on every
/// wake-up, and a wake-up happens only for five reasons: the next due moment
/// arrived, the todo list changed, the meeting list changed, a snooze entry
/// changed, or the settings changed. A future snooze is just another due
/// moment in the same deadline comparison, so it adds no timer or polling.
/// Nothing polls, and a disabled scheduler wakes for none of the first four.
pub async fn run<F>(
    todo_store: Arc<TodoStore>,
    meeting_store: Arc<MeetingStore>,
    settings: watch::Receiver<ReminderSettings>,
    snoozes: watch::Receiver<Vec<SnoozeEntry>>,
    notify: F,
) where
    F: Fn(Reminder),
{
    run_with_list(
        todo_store.subscribe(),
        meeting_store.subscribe(),
        settings,
        snoozes,
        || reminder_items(&todo_store),
        || meeting_store.list(),
        notify,
        || Local::now().timestamp(),
    )
    .await;
}

/// Reminders only ever concern open rows; completed and archived rows stay out
/// of the per-wake read instead of cloning the whole list.
pub(super) fn reminder_items(store: &TodoStore) -> Vec<TodoItem> {
    store.list_active()
}

pub(super) async fn run_with_list<F, G, H, C>(
    mut list: watch::Receiver<u64>,
    mut meetings: watch::Receiver<u64>,
    mut settings: watch::Receiver<ReminderSettings>,
    mut snoozes: watch::Receiver<Vec<SnoozeEntry>>,
    read_items: G,
    read_meetings: H,
    notify: F,
    clock: C,
) where
    F: Fn(Reminder),
    G: Fn() -> Vec<TodoItem>,
    H: Fn() -> Vec<MeetingItem>,
    C: Fn() -> i64,
{
    let mut fired = FiredSet::default();
    // Start as if enabled, so the first pass keeps the startup grace rule
    // instead of treating moments it finds already past as "spent while off".
    let mut was_enabled = true;
    // No startup replay: deadlines and meetings that elapsed while the app was
    // closed stay silent. Only moments arriving from now on produce a reminder.
    loop {
        let current = *settings.borrow_and_update();
        if !current.enabled {
            // A disabled scheduler neither clones task notes/progress nor
            // wakes for task or meeting edits. Re-enable reloads the latest
            // lists below.
            was_enabled = false;
            if settings.changed().await.is_err() {
                return;
            }
            continue;
        }
        let _ = list.borrow_and_update();
        let _ = meetings.borrow_and_update();
        let snooze_items = snoozes.borrow_and_update().clone();
        let items = read_items();
        let meeting_items = read_meetings();
        // One clock snapshot per pass feeds both the firing decision and the
        // next-wake calculation; only the remaining sleep reads the clock again.
        let now = clock();
        fired.prune(now);
        let mut schedule = PreparedSchedule::new_with_snoozes(
            &items,
            &meeting_items,
            &snooze_items,
            current.lead_seconds(),
            &Local,
            local_date_at(now),
        );
        for reminder in pass_prepared(&mut schedule, current, now, &mut was_enabled, &mut fired) {
            notify(reminder);
        }
        let sleep = next_sleep_prepared(&mut schedule, now, &fired, clock());
        tokio::select! {
            _ = tokio::time::sleep(sleep) => {}
            // All senders live as long as the application, so a closed
            // channel means the app is tearing down: stop quietly.
            changed = list.changed() => if changed.is_err() { return },
            changed = meetings.changed() => if changed.is_err() { return },
            changed = snoozes.changed() => if changed.is_err() { return },
            changed = settings.changed() => if changed.is_err() { return },
        }
    }
}
