// AM-CONTRACT FLOW-26: 仅从已有传送带日志读取历史状态。 验收 FLOW4。
use auto_monitor_core::conveyor;
use std::{ffi::OsString, path::Path};

const HELP: &str = "auto-monitor-cli conveyor status --state-dir <历史日志目录>";

pub(super) fn run(args: &[OsString]) -> Result<i32, String> {
    match args {
        [help] if help == "--help" => println!("{HELP}"),
        [action, option, directory] if action == "status" && option == "--state-dir" => {
            println!("{}", conveyor::status(Path::new(directory))?);
        }
        [action, ..] if matches!(action.to_str(), Some("submit" | "tool-check" | "watchdog")) => {
            return Err("conveyor 历史日志只读；请用 auto-monitor-cli tasks 接续项目任务".into());
        }
        _ => return Err(HELP.into()),
    }
    Ok(0)
}
