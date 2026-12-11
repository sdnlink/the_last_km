use std::env;

fn main() {
    // All desktop targets embed the shared frontend. Asset-only edits must
    // invalidate incremental native builds as well as clean CI builds.
    for entry in std::fs::read_dir("../../web").expect("read shared frontend") {
        let path = entry.expect("read frontend entry").path();
        if path.is_file()
            && matches!(
                path.extension().and_then(|s| s.to_str()),
                Some("html" | "css" | "js")
            )
        {
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }
    println!("cargo:rerun-if-changed=../../console/static/translations.js");
    println!("cargo:rerun-if-changed=../../console/static/favicon.svg");
    let commands: &'static [&'static str] =
        if env::var_os("CARGO_FEATURE_DESKTOP_ACCEPTANCE").is_some() {
            &[
                "list_tasks",
                "desktop_ready",
                "clipboard_image",
                "start_module",
                "create_task",
                "task_action",
                "module_logs",
                "task_operation",
                "service_operation",
                "check_update",
                "install_update",
                "acceptance_report",
            ]
        } else {
            &[
                "list_tasks",
                "desktop_ready",
                "clipboard_image",
                "start_module",
                "create_task",
                "task_action",
                "module_logs",
                "task_operation",
                "service_operation",
                "check_update",
                "install_update",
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
