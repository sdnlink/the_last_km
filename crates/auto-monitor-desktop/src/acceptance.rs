//! Included exclusively in the CI acceptance feature, never in release bundles.
use serde_json::{json, Value};
use tauri::{webview::PageLoadPayload, AppHandle, Webview};
#[tauri::command]
pub fn acceptance_report(app: AppHandle, result: Value) -> Result<(), String> {
    let root = std::env::var_os("AUTO_MONITOR_DESKTOP_ACCEPTANCE")
        .map(std::path::PathBuf::from)
        .ok_or("Missing acceptance directory")?;
    let config: Value = serde_json::from_slice(
        &std::fs::read(root.join("config.json")).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let phase = config["phase"]
        .as_u64()
        .filter(|p| [1, 2, 3, 4].contains(p))
        .ok_or("Invalid acceptance phase")?;
    let target = root.join(format!("phase-{phase}.json"));
    let mut output = std::fs::File::create(target).map_err(|e| e.to_string())?;
    serde_json::to_writer(
        &mut output,
        &json!({"platform":std::env::consts::OS,"phase":phase,"result":result}),
    )
    .map_err(|e| e.to_string())?;
    output.sync_all().map_err(|e| e.to_string())?;
    app.exit(if result["passed"] == true { 0 } else { 1 });
    Ok(())
}
pub fn loaded(webview: &Webview, payload: &PageLoadPayload<'_>) {
    if payload.event() != tauri::webview::PageLoadEvent::Finished {
        return;
    }
    let Some(root) = std::env::var_os("AUTO_MONITOR_DESKTOP_ACCEPTANCE") else {
        return;
    };
    let result = (|| -> Result<(), String> {
        let config: Value = serde_json::from_slice(
            &std::fs::read(std::path::PathBuf::from(root).join("config.json"))
                .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        let script = format!(
            "(()=>{{const config={config};{} }})()",
            include_str!("../../../web/tests/desktop-acceptance.js")
        );
        webview.eval(&script).map_err(|e| e.to_string())
    })();
    if let Err(error) = result {
        eprintln!("Desktop acceptance initialization: {error}");
    }
}
