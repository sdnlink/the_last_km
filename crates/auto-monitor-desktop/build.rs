use std::{env, fs, path::PathBuf};

fn main() {
    let commands: &'static [&'static str] =
        if env::var_os("CARGO_FEATURE_DESKTOP_ACCEPTANCE").is_some() {
            &[
                "list_tasks",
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
    println!("cargo:rerun-if-changed=icons/icon.png");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // A Windows ICO can embed the same 32×32 RGBA PNG used by the window.
        let png = include_bytes!("icons/icon.png");
        let mut ico = vec![0, 0, 1, 0, 1, 0, 32, 32, 0, 0, 1, 0, 32, 0];
        ico.extend((png.len() as u32).to_le_bytes());
        ico.extend(22_u32.to_le_bytes());
        ico.extend(png);
        let path =
            PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory")).join("app.ico");
        fs::write(&path, ico).expect("write Windows icon");
        attributes = attributes
            .windows_attributes(tauri_build::WindowsAttributes::new().window_icon_path(path));
    }
    tauri_build::try_build(attributes).expect("build Tauri desktop");
}
