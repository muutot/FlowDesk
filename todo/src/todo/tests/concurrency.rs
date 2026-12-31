use super::*;
use std::sync::{Arc, Barrier};
use std::thread;

#[test]
fn concurrent_create_and_update_keep_both_changes_on_disk() {
    let dir = TempDir::new("concurrent-create-update");
    let s = Arc::new(store(&dir));
    let base = s.create(input("基础")).unwrap();

    let barrier = Arc::new(Barrier::new(2));
    let creator = {
        let s = Arc::clone(&s);
        let barrier = Arc::clone(&barrier);
        thread::spawn(move || {
            barrier.wait();
            s.create(input("并发新建")).unwrap()
        })
    };
    let updater = {
        let s = Arc::clone(&s);
        let barrier = Arc::clone(&barrier);
        let id = base.id.clone();
        thread::spawn(move || {
            barrier.wait();
            s.update(
                &id,
                TodoPatch {
                    title: Some("并发更新".into()),
                    ..Default::default()
                },
            )
            .unwrap()
        })
    };
    let created = creator.join().unwrap();
    let updated = updater.join().unwrap();
    assert_eq!(created.title, "并发新建");
    assert_eq!(updated.title, "并发更新");

    let listed = s.list();
    assert_eq!(listed.len(), 2);
    assert!(listed
        .iter()
        .any(|item| item.id == base.id && item.title == "并发更新"));
    assert!(listed
        .iter()
        .any(|item| item.id == created.id && item.title == "并发新建"));
    assert_eq!(TodoStore::load(dir.file()).list(), listed);
}

#[test]
fn many_concurrent_creates_are_all_kept() {
    let dir = TempDir::new("concurrent-creates");
    let s = Arc::new(store(&dir));
    let barrier = Arc::new(Barrier::new(4));
    let mut handles = Vec::new();
    for worker in 0..4 {
        let s = Arc::clone(&s);
        let barrier = Arc::clone(&barrier);
        handles.push(thread::spawn(move || {
            barrier.wait();
            for index in 0..4 {
                s.create(input(&format!("并发 {worker}-{index}"))).unwrap();
            }
        }));
    }
    for handle in handles {
        handle.join().unwrap();
    }
    let listed = s.list();
    assert_eq!(listed.len(), 16);
    assert_eq!(TodoStore::load(dir.file()).list(), listed);
}

#[test]
fn persist_failure_leaves_memory_disk_and_subscribers_unchanged() {
    let dir = TempDir::new("persist-failure");
    let s = store(&dir);
    let base = s.create(input("原始")).unwrap();
    let before = s.list();
    let before_disk = fs::read(dir.file()).unwrap();
    let rx = s.subscribe();
    fs::create_dir(dir.0.join("todos.json.tmp")).unwrap();

    assert!(s.create(input("失败新建")).is_err());
    assert!(s
        .update(
            &base.id,
            TodoPatch {
                title: Some("失败更新".into()),
                ..Default::default()
            },
        )
        .is_err());
    assert!(s.set_done(&base.id, true).is_err());
    assert!(s.add_progress(&base.id, "失败进度").is_err());
    assert!(s.delete(&base.id).is_err());

    assert_eq!(s.list(), before);
    assert_eq!(fs::read(dir.file()).unwrap(), before_disk);
    assert!(!rx.has_changed().unwrap());
}

#[test]
fn snapshot_write_failure_keeps_completed_items_in_memory() {
    let dir = TempDir::new("snapshot-failure");
    let s = store(&dir);
    let done = s.create(input("已完成")).unwrap();
    s.set_done(&done.id, true).unwrap();
    let before = s.list();
    let before_disk = fs::read(dir.file()).unwrap();
    let rx = s.subscribe();
    fs::create_dir(dir.0.join("todos.json.import-snapshot.tmp")).unwrap();

    assert!(s.clear_done_with_snapshot().is_err());
    assert_eq!(s.list(), before);
    assert_eq!(fs::read(dir.file()).unwrap(), before_disk);
    assert!(!rx.has_changed().unwrap());
    assert!(!dir.0.join("todos.json.import-snapshot").exists());
}
