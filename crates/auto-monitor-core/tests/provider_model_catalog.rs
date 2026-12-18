//! Real stdio catalog exchange. The controlled peer rejects every non-catalog operation.
use auto_monitor_core::providers::{
    local_model_catalog, model_catalog, DiscoveryOptions, ProviderAvailability,
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, env, fs, path::PathBuf, process::Command};

struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn catalog_exposes_connection_modes_without_credentials_or_model_calls() {
    let root=env::temp_dir().join(format!("connection-catalog-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    fs::create_dir(&root).unwrap();let _cleanup=Fixture(root.clone());
    let settings=root.join("agent-settings.json");
    fs::write(&settings,json!({"agents":{"codex":{"auth_mode":"api_key","api_key":"synthetic-connection-secret","endpoint":"https://gateway.invalid/v1"},"glm":{"auth_mode":"api_key","api_key":"synthetic-glm-secret"}}}).to_string()).unwrap();
    let options=DiscoveryOptions{settings_path:Some(settings),home_directory:Some(root),..Default::default()};
    let catalog=model_catalog(&options,&BTreeMap::new(),&env::temp_dir());
    assert_eq!(catalog["connections"]["codex"]["api_configured"],true);
    assert_eq!(catalog["connections"]["codex"]["cli_supported"],true);
    assert_eq!(catalog["connections"]["glm"]["cli_supported"],false);
    assert!(catalog["cli_models"].is_object());
    assert!(!catalog.to_string().contains("synthetic-"));
    assert!(!catalog.to_string().contains("gateway.invalid"));
}

#[test]
fn codex_catalog_reads_all_pages_and_preserves_fallbacks_without_model_calls() {
    let root = env::temp_dir().join(format!(
        "codex-catalog-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&root).unwrap();
    let _cleanup = Fixture(root.clone());
    let source = root.join("peer.rs");
    fs::write(&source, r###"
use std::{fs,io::{self,BufRead,Write}};
fn send(value:&str){
 let mut out=io::stdout().lock();
 for bytes in value.as_bytes().chunks(7){out.write_all(bytes).unwrap();out.flush().unwrap();}
 out.write_all(b"\r\n").unwrap();out.flush().unwrap();
}
fn main(){
 let args:Vec<_>=std::env::args().skip(1).collect();
 assert_eq!(args[0],"app-server");
 assert!(args.iter().any(|a|a=="model_provider=\"openai\""));
 assert!(!args.join(" ").contains("synthetic-secret"));

 assert_eq!(std::env::var("OPENAI_BASE_URL").unwrap(),"https://catalog-test.invalid/v1");
 let mode=fs::read_to_string("mode").unwrap();
 let mut log=fs::OpenOptions::new().create(true).append(true).open("requests.log").unwrap();
 for line in io::stdin().lock().lines(){let line=line.unwrap();writeln!(log,"{line}").unwrap();
  if line.contains("\"method\":\"initialize\""){
   if mode=="unsupported"{send(r#"{"id":1,"error":{"code":-32601,"message":"synthetic-secret"}}"#);continue;}
   send(r#"{"id":1,"result":{"userAgent":"catalog-test"}}"#);
  }else if line.contains("\"method\":\"initialized\""){continue;}
  else if line.contains("\"method\":\"model/list\""){
   assert!(line.contains("\"includeHidden\":false"));
   if mode=="silent"{std::thread::sleep(std::time::Duration::from_secs(30));continue;}
   if line.contains("\"id\":2"){
    send(r#"{"method":"catalog/status","params":{"message":"ready"}}"#);
    send(r#"{"id":2,"result":{"data":[{"id":"ui-alias","model":"live-first","displayName":"模型 第一页","supportedReasoningEfforts":[{"reasoningEffort":"medium"},{"reasoningEffort":"high"}],"api_key":"synthetic-secret"},{"id":"hidden-model","hidden":true}],"nextCursor":"page-2"}}"#);
   }else if line.contains("\"id\":3"){
    assert!(line.contains("\"cursor\":\"page-2\""));
    if mode=="repeat"{send(r#"{"id":3,"result":{"data":[],"nextCursor":"page-2"}}"#);}
    else if mode=="malformed"{send(r#"{"id":3,"result":{"data":"invalid"}}"#);}
    else if mode=="mismatch"{send(r#"{"id":999,"result":{"data":[]}}"#);}
    else{send(r#"{"id":3,"result":{"data":[{"id":"live-last","displayName":"模型 最后一页"},{"id":"cached-model","displayName":"Updated cache label"}],"nextCursor":null}}"#);}
   }else{panic!("unexpected model page: {line}");}
  }else{panic!("non-catalog request: {line}");}
 }
}
"###).unwrap();
    let bin = root.join("Codex CLI 程序");
    fs::create_dir_all(&bin).unwrap();
    let program = bin.join(format!("codex{}", env::consts::EXE_SUFFIX));
    let output = Command::new(env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .arg(&source)
        .arg("-o")
        .arg(&program)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let programs = vec![program];
    #[cfg(windows)]
    let programs = {
        let mut programs = programs;
        let shim = bin.join("codex.cmd");
        fs::write(&shim, "@echo off\r\n\"%~dp0codex.exe\" %*\r\n").unwrap();
        programs.push(shim);
        programs
    };
    for mode in [
        "paged",
        "repeat",
        "malformed",
        "mismatch",
        "unsupported",
        "silent",
    ] {
        let case = root.join(mode);
        fs::create_dir_all(case.join("codex-home")).unwrap();
        fs::write(case.join("mode"), mode).unwrap();
        for program in &programs {
            let output = Command::new(env::current_exe().unwrap())
                .args([
                    "--ignored",
                    "--exact",
                    "catalog_scenario_child",
                    "--nocapture",
                ])
                .env("AUTO_MONITOR_CATALOG_CASE", &case)
                .env("AUTO_MONITOR_CATALOG_PROGRAM", program)
                .env("CODEX_HOME", case.join("codex-home"))
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{mode}: {}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
}

#[test]
#[ignore = "isolated environment child invoked by the catalog regression"]
fn catalog_scenario_child() {
    let root = PathBuf::from(env::var_os("AUTO_MONITOR_CATALOG_CASE").unwrap());
    let program = PathBuf::from(env::var_os("AUTO_MONITOR_CATALOG_PROGRAM").unwrap());
    let cache = root.join("codex-home/models_cache.json");
    // Codex cache includes long model instructions. A small 2 MiB file cap used
    // to discard the complete catalog, including on Windows UTF-8 BOM files.
    let value = json!({"models":[{"slug":"cached-model","display_name":"Cached model","base_instructions":"x".repeat(2*1024*1024),"api_key":"synthetic-secret"},{"slug":"hidden-model","visibility":"hide"}]});
    let mut bytes = b"\xef\xbb\xbf".to_vec();
    bytes.extend(serde_json::to_vec(&value).unwrap());
    fs::write(&cache, &bytes).unwrap();
    let settings = root.join("agent-settings.json");
    fs::write(
        &settings,
        json!({"agents":{"codex":{"model":"saved-custom","auth_mode":"existing","api_key":"synthetic-secret","endpoint":"https://catalog-test.invalid/v1"}}})
            .to_string(),
    )
    .unwrap();
    let options = DiscoveryOptions {
        home_directory: Some(root.clone()),
        settings_path: Some(settings.clone()),
        ..Default::default()
    };
    let ids = |catalog: &Value| {
        catalog["models"]["codex"]["models"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["id"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ids(&local_model_catalog(&options)),
        ["cached-model", "saved-custom"]
    );
    let available = BTreeMap::from([("codex", ProviderAvailability::Available(program))]);
    let started = std::time::Instant::now();
    let catalog = model_catalog(&options, &available, &root);
    let mode = fs::read_to_string(root.join("mode")).unwrap();
    assert!(started.elapsed() < std::time::Duration::from_secs(12));
    if mode == "paged" {
        assert_eq!(catalog["models"]["codex"]["models"][1]["supported_reasoning_efforts"],json!(["medium","high"]));
        assert_eq!(
            ids(&catalog),
            ["cached-model", "live-first", "live-last", "saved-custom"]
        );
        assert_eq!(
            catalog["models"]["codex"]["models"][1]["label"],
            "模型 第一页"
        );
        assert_eq!(
            catalog["models"]["codex"]["models"][0]["label"],
            "Updated cache label"
        );
    } else {
        assert_eq!(ids(&catalog), ["cached-model", "saved-custom"]);
        assert!(catalog["models"]["codex"]["note"]
            .as_str()
            .unwrap()
            .contains("查询未完成"));
    }
    assert!(!catalog.to_string().contains("synthetic-secret"));
    assert_eq!(fs::read(cache).unwrap(), bytes);
    let requests = fs::read_to_string(root.join("requests.log")).unwrap();
    for line in requests.lines() {
        let request: Value = serde_json::from_str(line).unwrap();
        assert!(["initialize", "initialized", "model/list"]
            .contains(&request["method"].as_str().unwrap()));
    }
    // Settings alone must also work without a discoverable home or CLI.
    let options = DiscoveryOptions {
        settings_path: Some(settings),
        ..Default::default()
    };
    assert_eq!(ids(&local_model_catalog(&options)), ["saved-custom"]);
}
