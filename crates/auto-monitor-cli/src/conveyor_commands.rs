// AM-CONTRACT CV-15: 解析状态和投递操作，成功返回 JSON，拒收时附原消息。
use auto_monitor_core::conveyor;
use serde_json::json;
use std::{ffi::OsString, fs, path::Path};

const HELP: &str = "auto-monitor-cli conveyor status --state-dir <目录>\nauto-monitor-cli conveyor submit --state-dir <目录> --as <角色> --file <消息.json>\nauto-monitor-cli conveyor <tool-check|watchdog> --state-dir <目录> --file <可信配置.json>";

pub(super) fn run(args: &[OsString]) -> Result<i32, String> {
    match args {
        [help] if help == "--help" => println!("{HELP}"),
        [action, option, directory] if action == "status" && option == "--state-dir" => {
            println!("{}", conveyor::status(Path::new(directory))?);
        }
        [action, option, directory, file_flag, file]
            if (action == "tool-check" || action == "watchdog")
                && option == "--state-dir"
                && file_flag == "--file" =>
        {
            let input = serde_json::from_slice(&fs::read(file).map_err(|error| error.to_string())?)
                .map_err(|error| error.to_string())?;
            let output = if action == "tool-check" {
                conveyor::tool_check(Path::new(directory), &input)?
            } else {
                conveyor::watchdog_check(Path::new(directory), &input)?
            };
            println!("{output}");
        }
        [action, option, directory, as_flag, role, file_flag, file]
            if action == "submit"
                && option == "--state-dir"
                && as_flag == "--as"
                && file_flag == "--file" =>
        {
            let actor =
                serde_json::from_value(json!(role.to_str())).map_err(|error| error.to_string())?;
            let raw = fs::read_to_string(file).map_err(|error| error.to_string())?;
            match conveyor::submit(Path::new(directory), actor, &raw) {
                Ok(result) => println!("{result}"),
                Err(reason) => {
                    println!(
                        "{}",
                        json!({"accepted":false,"reason":reason,"original":raw})
                    );
                    return Ok(2);
                }
            }
        }
        _ => return Err(HELP.into()),
    }
    Ok(0)
}
