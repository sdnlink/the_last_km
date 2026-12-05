use auto_monitor_core::{LogEvent, Module, ModuleStatus, RunStatus, Task};

#[test]
fn task_and_module_log_events_keep_their_own_identity_and_status() {
    let first = Task {
        id: "task-one".into(),
        name: "First".into(),
        status: RunStatus::Running,
        modules: vec![Module {
            id: "module-a".into(),
            name: "A".into(),
            status: ModuleStatus::Succeeded,
        }],
    };
    let second = Task {
        id: "task-two".into(),
        name: "Second".into(),
        status: RunStatus::Failed,
        modules: vec![Module {
            id: "module-b".into(),
            name: "B".into(),
            status: ModuleStatus::Failed,
        }],
    };
    let first_log = LogEvent::new(&first.id, &first.modules[0].id, "first output");
    let second_log = LogEvent::new(&second.id, &second.modules[0].id, "second output");

    assert_eq!(
        (
            first_log.task_id.as_str(),
            first_log.module_id.as_str(),
            first_log.message.as_str()
        ),
        ("task-one", "module-a", "first output")
    );
    assert_eq!(
        (
            second_log.task_id.as_str(),
            second_log.module_id.as_str(),
            second_log.message.as_str()
        ),
        ("task-two", "module-b", "second output")
    );
    assert_eq!(first.status, RunStatus::Running);
    assert_eq!(first.modules[0].status, ModuleStatus::Succeeded);
    assert_eq!(second.status, RunStatus::Failed);
    assert_eq!(second.modules[0].status, ModuleStatus::Failed);
}
