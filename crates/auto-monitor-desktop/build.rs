use std::env;

fn main() {
    let commands: &'static [&'static str] =
        if env::var_os("CARGO_FEATURE_DESKTOP_ACCEPTANCE").is_some() {
            &[
                "list_tasks",
                "desktop_ready",
                "start_module",
                "create_task",
                "task_action",
                "module_logs",
                "task_operation",
                "service_operation",
                "acceptance_report",
            ]
        } else {
            &[
                "list_tasks",
                "desktop_ready",
                "start_module",
                "create_task",
                "task_action",
                "module_logs",
                "task_operation",
                "service_operation",
            ]
        };
    let mut attributes = tauri_build::Attributes::new()
        .app_manifest(tauri_build::AppManifest::new().commands(commands));
    println!("cargo:rerun-if-changed=icons/icon.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        attributes = attributes.windows_attributes(
            tauri_build::WindowsAttributes::new().window_icon_path("icons/icon.ico"),
        );
    }
    tauri_build::try_build(attributes).expect("build Tauri desktop");
}
