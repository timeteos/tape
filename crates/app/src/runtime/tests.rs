use super::{RuntimeNode, SessionTasks};

#[test]
fn aborting_session_tasks_stops_them_and_later_spawns() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let tasks = SessionTasks::default();

    let (running_tx, running_rx) = tokio::sync::oneshot::channel::<()>();
    tasks.spawn(runtime.handle(), async move {
        let _keep_alive = running_tx;
        std::future::pending::<()>().await;
    });
    tasks.abort_all();
    // The sender is dropped when the aborted task is dropped.
    assert!(runtime.block_on(running_rx).is_err());

    let (late_tx, late_rx) = tokio::sync::oneshot::channel::<()>();
    tasks.spawn(runtime.handle(), async move {
        let _keep_alive = late_tx;
        std::future::pending::<()>().await;
    });
    assert!(runtime.block_on(late_rx).is_err());
}

#[test]
fn concurrent_updates_are_not_lost() {
    let node = RuntimeNode::named("test.counter", 0_u64);
    let threads: Vec<_> = (0..8)
        .map(|_| {
            let node = node.clone();
            std::thread::spawn(move || {
                for _ in 0..500 {
                    node.update(|value| *value += 1);
                }
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }
    assert_eq!(node.current(), 8 * 500);
}

#[test]
fn unchanged_values_do_not_notify_subscribers() {
    let node = RuntimeNode::named("test.dedupe", String::from("a"));
    let updates = node.view_node().updates;

    node.publish(String::from("a"));
    node.update(|value| value.make_ascii_lowercase());
    assert!(!updates.has_changed().unwrap());

    node.publish(String::from("b"));
    assert!(updates.has_changed().unwrap());
}
