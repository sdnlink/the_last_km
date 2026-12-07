use auto_monitor_core::execution::{run_command, ExecutionRequest};
use serde_json::json;
use std::{fs, process::Command};

#[test]
#[ignore = "spawned by the environment regression test"]
fn desktop_environment_fixture() {
    if std::env::var("AUTO_MONITOR_ENV_TEST_STAGE").as_deref() == Ok("target") {
        let value = json!({
            "gio": std::env::var("GIO_MODULE_DIR").ok(),
            "schemas": std::env::var("GSETTINGS_SCHEMA_DIR").ok(),
            "ime": std::env::var("GTK_IM_MODULE").ok(),
            "ime_cache": std::env::var("GTK_IM_MODULE_FILE").ok(),
            "pixbuf": std::env::var("GDK_PIXBUF_MODULE_FILE").ok(),
            "marker": std::env::var("AUTO_MONITOR_GUI_RUNTIME").ok(),
            "backup": std::env::var("AUTO_MONITOR_ORIGINAL_GIO_MODULE_DIR").ok(),
        });
        fs::write(
            std::env::var_os("AUTO_MONITOR_ENV_TEST_OUTPUT").unwrap(),
            value.to_string(),
        )
        .unwrap();
        return;
    }
    let result = run_command(&ExecutionRequest {
        program: std::env::current_exe().unwrap(),
        args: [
            "--exact",
            "desktop_environment_fixture",
            "--ignored",
            "--nocapture",
        ]
        .into_iter()
        .map(Into::into)
        .collect(),
        cwd: std::env::current_dir().unwrap(),
        environment: vec![
            ("AUTO_MONITOR_ENV_TEST_STAGE".into(), "target".into()),
            ("GSETTINGS_SCHEMA_DIR".into(), "explicit-request".into()),
        ],
    })
    .unwrap();
    assert!(result.status.success());
}

#[test]
fn target_commands_restore_the_users_environment_and_keep_explicit_overrides() {
    let output = std::env::temp_dir().join(format!("desktop-env-{}.json", std::process::id()));
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "desktop_environment_fixture",
            "--ignored",
            "--nocapture",
        ])
        .env("AUTO_MONITOR_GUI_RUNTIME", "1")
        .env("GTK_IM_MODULE", "xim")
        .env("AUTO_MONITOR_ORIGINAL_GTK_IM_MODULE", "fcitx")
        .env("GTK_IM_MODULE_FILE", "private-immodules.cache")
        .env_remove("AUTO_MONITOR_ORIGINAL_GTK_IM_MODULE_FILE")
        .env("GIO_MODULE_DIR", "private-gui-modules")
        .env("GSETTINGS_SCHEMA_DIR", "private-gui-schemas")
        .env("GDK_PIXBUF_MODULE_FILE", "private-gui-pixbuf")
        .env(
            "AUTO_MONITOR_ORIGINAL_GIO_MODULE_DIR",
            "original-user-modules",
        )
        .env_remove("AUTO_MONITOR_ORIGINAL_GSETTINGS_SCHEMA_DIR")
        .env_remove("AUTO_MONITOR_ORIGINAL_GDK_PIXBUF_MODULE_FILE")
        .env("AUTO_MONITOR_ENV_TEST_STAGE", "driver")
        .env("AUTO_MONITOR_ENV_TEST_OUTPUT", &output)
        .status()
        .unwrap();
    assert!(status.success());
    let value: serde_json::Value = serde_json::from_slice(&fs::read(&output).unwrap()).unwrap();
    fs::remove_file(output).unwrap();
    assert_eq!(
        value,
        json!({"gio":"original-user-modules", "schemas":"explicit-request", "pixbuf":null, "ime":"fcitx", "ime_cache":null, "marker":null, "backup":null})
    );
}
