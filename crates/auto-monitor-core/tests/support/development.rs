//! Test roles exercise actual preparation turns before implementation, without changing controller state.
use serde_json::{json, Value};
use std::{collections::BTreeSet, fs, path::Path, process::Command};
const STAGES: [&str; 4] = ["design_document", "scaffold", "pseudocode", "function_contracts"];
const SOURCE: &str = "delivery.sh";
const SIGNATURE: &str = "deliver()";
const SKELETON: &str = "deliver() { :; }\n";
const COMMENT: &str = "无参数；输出约定文本；无外部写入；失败由调用方保留；覆盖当前冻结需求";

/// Expand only an explicit role plan; accepted preparations remain owned by the controller.
pub fn plan(context: &Value, report: &mut Value) {
    if !report["plan"].is_array() || report["plan"].as_array().unwrap().is_empty() { return; }
    let mut tasks = report["plan"].as_array().unwrap().clone();
    let criteria: BTreeSet<String> = tasks.iter().flat_map(|t| t["criterion_ids"].as_array().unwrap().iter().map(|v|v.as_str().unwrap().to_owned())).collect();
    let criteria: Vec<_> = criteria.into_iter().collect();
    let mut preparation=Vec::new();
    let mut previous=String::new();
    let suffix=if context["accepted"].as_array().is_some_and(|rows|rows.iter().any(|id|id.as_str().unwrap_or("").starts_with("PREP-"))) {format!("-{}",&context["report_template"]["spec_version"].as_str().unwrap_or("replan")[..8])}else{String::new()};
    for stage in STAGES {
        let id=format!("PREP-{stage}{suffix}");
        let file=format!("docs/development/{stage}{suffix}.json");
        let mut task=tasks[0].clone();
        let object=task.as_object_mut().unwrap();
        for field in ["kind","targets","integration_scope","atomic_reason","publication_source_task"] {object.remove(field);}
        task["id"]=json!(id);task["file"]=json!(file);task["symbol"]=json!(stage);
        task["delivery_scope"]=json!("function");task["criterion_ids"]=json!(criteria);
        task["depends_on"]=if previous.is_empty(){json!([])}else{json!([previous])};
        task["edit_files"]=if ["scaffold","function_contracts"].contains(&stage){json!([SOURCE])}else{json!([])};
        task["test_files"]=json!([]);task["dispatch_requirements"]=Value::Null;
        task["development_stage"]=json!(stage);task["development_artifact"]=json!(file);
        task["check_ids"]=json!([context["workflow_contract"]["frozen_spec"]["requirements"].as_array().or_else(||context["workflow_contract"]["requirements"].as_array()).and_then(|rows|rows.iter().find_map(|r|r["precheck_ids"].as_array().and_then(|ids|ids.first()).and_then(Value::as_str))).unwrap_or("syntax")]);
        preparation.push(task);previous=id;
    }
    for task in &mut tasks {
        let verify=task["kind"]=="verification";
        task["development_stage"]=json!(if verify{"verification"}else{"implementation"});
        task["development_artifact"]=json!("");
        task["depends_on"].as_array_mut().unwrap().push(json!(previous));
        if !verify {
            task["file"]=json!(SOURCE);task["symbol"]=json!("deliver");
            task["edit_files"].as_array_mut().unwrap().push(json!(SOURCE));
        }
    }
    preparation.extend(tasks);report["plan"]=json!(preparation);
}

/// Write one permitted artifact or independently inspect it; return false for business turns.
pub fn turn(context: &Value, report: &mut Value) -> bool {
    let stage=context["task"]["development_stage"].as_str().unwrap_or("");
    if !STAGES.contains(&stage) || !matches!(context["stage"].as_str(), Some("execute"|"review")){return false;}
    let root=Path::new(context["workspace"].as_str().unwrap());
    let file=root.join(context["task"]["development_artifact"].as_str().unwrap());
    let criteria=context["task"]["criterion_ids"].clone();
    let document=json!({"version":1,"stage":stage,"criterion_ids":criteria,"content":"冻结交付文本、函数接口及失败恢复；复用 Shell；逐阶段独立审查，不提前修改业务输出。",
        "functions":if stage=="design_document"{json!([])}else{json!([{"id":"deliver","file":SOURCE,"symbol":"deliver","signature":SIGNATURE,"criterion_ids":criteria,
        "steps":if stage=="scaffold"{json!([])}else{json!(["返回冻结需求中的完整文本","调用方读取真实输出并断言","失败保留日志和候选"])},"comment":if stage=="function_contracts"{COMMENT}else{""}}])}});
    if context["stage"]=="execute" && context["read_only"]!=true {
        fs::create_dir_all(file.parent().unwrap()).unwrap();fs::write(&file,document.to_string()).unwrap();
        if stage=="scaffold"{fs::write(root.join(SOURCE),SKELETON).unwrap();}
        if stage=="function_contracts" {
            assert_eq!(fs::read_to_string(root.join(SOURCE)).unwrap(),SKELETON);
            fs::write(root.join(SOURCE),format!("# AM-CONTRACT deliver: {COMMENT}\n{SKELETON}")).unwrap();
        }
    } else if context["stage"]=="review" { report["action"]=json!("accept"); }
    assert_eq!(serde_json::from_slice::<Value>(&fs::read(&file).unwrap()).unwrap(),document);
    if stage!="design_document"{assert!(fs::read_to_string(root.join(SOURCE)).unwrap().contains(SIGNATURE));}
    let log=Path::new(context["execution_root"].as_str().unwrap()).join("stage-check.log");
    fs::write(&log,format!("verified {stage} artifact and function inventory\n")).unwrap();
    if context["stage"]=="execute" {
    if let Some(requirements)=context["workflow_contract"]["requirements"].as_array() {
        report["claims"]=json!(requirements.iter().filter(|r| context["task"]["criterion_ids"].as_array().unwrap().contains(&r["criterion_id"])).map(|r|json!({"ref_requirement":r["id"],"implementation":file,"verification":log})).collect::<Vec<_>>());
    }
    }
    report["evidence"]=json!([file]);
    report["execution_results"]=json!([{"check_id":context["task"]["check_ids"][0],"command":"read stage artifact and source signature","status":"passed","exit_code":0,"stdout":log,"stderr":"","artifacts":[log,file]}]);
    true
}

/// Implement the reviewed function and compare real subprocess output to the business artifact.
pub fn implement(root: &Path, target: &str) {
    let text=fs::read_to_string(root.join(target)).unwrap();
    let quoted=text.replace('\'',"'\\''");
    fs::write(root.join(SOURCE),format!("# AM-CONTRACT deliver: {COMMENT}\n{SIGNATURE} {{ printf '%s' '{quoted}'; }}\n")).unwrap();
    let result=Command::new("sh").args(["-c",". ./delivery.sh; deliver"]).current_dir(root).output().unwrap();
    assert!(result.status.success());assert_eq!(result.stdout,text.as_bytes());
}
