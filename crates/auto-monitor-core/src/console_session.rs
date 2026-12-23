// AM-CONTRACT CONTINUE_ROUTE: 输入沿冻结签名，约束：选择会话照旧get构造history view；can_continue=true只在workflow可读且选中有效；send比较payload.revision与当前revision；chosen为历史owner；current.rebind_chat(chosen)准备新请求；busy及idle返回旧view归属session/revision/read_only并更新messages与busy，不替换历史归属；无workflow沿latest_chat_history且can_continue=false；无授权不提交。输出沿既有接口，实际错误保留且不绕过原权限、预算和版本核验。
// AM-CONTRACT CONTINUE_OPS: 输入沿冻结签名，约束：出队沿activate_chat完整revision核验；循环外expected=request.revision并固定原binding/calls与diagnosis.error fallback；每操作前用固定原error fallback重新Failure.read_mode并比较其id==expected，原binding/calls一致、operations_allowed=true及占用规则；任何失配拒绝后停止；同一占用批次操作成功后，用相同error fallback重新读取Failure.id更新局部expected，始终保留原binding/calls，不修改原request，不在每轮重置expected；取消、失败停止；start/resume只能末项；pending操作保留，不自动重放。输出沿既有接口，实际错误保留且不绕过原权限、预算和版本核验。
// AM-CONTRACT CHAT_QUEUE_RUN: 输入沿冻结签名，职责：每任务独立线程在短状态锁内出队并激活，input_reviews占用保持到批次完成；原execute执行模型并保存错误；正常授权消息沿既有task_operations执行与审计，旧绑定不执行操作；每条结束取下一条；取消时将queued标为failed并保留请求；空队列与移除占用在同一锁内完成；其他input_reviews[task_id]占用时在无锁状态等待50ms重查，线程保留chat占用避免新写入；需求分析结束释放原键后自动唤醒，无须修改control_listener。；模型和磁盘历史读取在全局state锁外；激活前仅短锁复制running占用状态与当前版本。执行每个task_operations前重新读取workflow并核对binding/calls及running占用；非pause/stop操作在工作区占用或绑定变化时明确拒绝并记录真实错误。。保留原始日志、候选与累计预算；只发布实际事件或执行结果，失败明确返回，不绕过正式校验。
// AM-CONTRACT CHAT_ROUTE: 输入沿冻结签名，职责：get/send/cancel保持版本校验；busy send先保存queued，不再拒绝；仅无chat worker时启动每任务线程；get唤醒持久queued，未完成analyzing标为中断；不在模型期间持Session锁；不同任务和菜单独立处理；只在复制record和占用时持state锁，磁盘读取释放state锁；input_reviews按任务key互斥，锁不覆盖模型调用。；每任务独立intake mutex串行保存/出队，新增Inner.chat_requests仅存各任务锁；全局input_reviews只短时查询/登记，不包住磁盘读取。。保留原始日志、候选与累计预算；只发布实际事件或执行结果，失败明确返回，不绕过正式校验。
// AM-CONTRACT AI_CHAT_ROUTE: AI_CHAT_ROUTE 输入沿现有签名，统一AI输入并保存本轮模型和推理配置，需求与管理经原入口处理，失败保留草稿、证据和累计预算，运行期保持单写入者。验收AIINPUT1、AIINPUT2、AIINPUT3
// AM-CONTRACT AI_INTAKE: AI_INTAKE 输入沿现有签名，统一AI输入并保存本轮模型和推理配置，需求与管理经原入口处理，失败保留草稿、证据和累计预算，运行期保持单写入者。验收AIINPUT1、AIINPUT2、AIINPUT3
// AM-CONTRACT CHAT_OPS 当前用户执行对话结束后经现有Session入口逐条处理task_operations并保存实际结果，失败停止后续操作，不重复执行相同消息。验收CHATEXEC1、CHATEXEC2、CHATEXEC3
// AM-CONTRACT ER10: 输入沿既有任务和候选绑定，recovery-status走只读入口；grant-attempt走现有active-review和running检查及Session锁。失败保留原记录并返回明确错误。旧诊断可重新生成，Referee独立建议路由，单次授权只放行Worker，裁决次数和累计预算保持。验收ENVROUTE、ENVCHOICE、ENVRESUME、ENVAUDIT
// AM-CONTRACT CHAT_SESSION: CHAT_SESSION1 CHAT_SESSION2 CHAT_SESSION3 get读取目录和可选session，旧故障只能只读；create/delete/clear同状态锁和分析互斥，校验当前故障revision；create和send选当前故障会话，未指定session旧调用沿legacy，取消保持原键。；返回完整视图附sessions和session，对delete/clear选择当前故障默认会话或空历史。 仅操作所属任务，错误保留原数据，既有版本和累计预算校验继续适用。
// AM-CONTRACT CHAT_ROUTING: CHAT1 CHAT2 CHAT3 CHAT4 分派任务对话并保护并发修改；分析中拒绝变更报告、需求、配置及清理，读取接口继续可用。
// AM-CONTRACT CHAT_LAUNCH: CHAT1 CHAT2 CHAT3 CHAT4 启动任务前在状态锁内检查分析占用，拒绝与对话并行执行，保留检查点和预算。
// AM-CONTRACT COMP-07: 对同一兼容运行目录在原生任务记录中保存唯一映射。 验收 COMPAT1。
// AM-CONTRACT COMP-08: 原生兼容入口沿现有导入和任务创建流程受理。 验收 COMPAT3。
//! Shared native task lifecycle for CLI, HTTP and Tauri. Python is not invoked.
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU8, Ordering},
        Arc, Mutex,
    },
    thread,
};

use crate::{
    execution::{run_with_limits, ExecutionRequest, ExecutionTimeouts, OutputStream},
    model::{Module, ModuleStatus, RunStatus, Task},
    storage::{load_task, save_json},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ModuleConfig {
    pub task_id: String,
    pub module_id: String,
    pub program: PathBuf,
    #[serde(default)]
    pub args: Vec<String>,
    pub cwd: PathBuf,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateTask {
    pub name: String,
    #[serde(default)]
    pub modules: Vec<CreateModule>,
    #[serde(default)]
    pub agent: Option<crate::agent_workflow::AgentTask>,
    #[serde(default)]
    pub attachments: Vec<String>,
    #[serde(default)]
    pub supervision: Option<crate::native_supervision::Preferences>,
    #[serde(default)]
    pub retention: Option<retention::Policy>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateModule {
    pub name: String,
    pub program: PathBuf,
    #[serde(default)]
    pub args: Vec<String>,
    pub cwd: PathBuf,
}

#[derive(Serialize, Clone, Debug)]
pub struct ModuleUpdate {
    pub task_id: String,
    pub module_id: String,
    #[serde(flatten)]
    pub event: ModuleEvent,
}

#[derive(Serialize, Clone, Debug)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ModuleEvent {
    Started,
    TaskStateChanged,
    Output {
        stream: &'static str,
        bytes: Vec<u8>,
    },
    Finished {
        success: bool,
        detail: String,
    },
}

#[derive(Clone, Serialize, Deserialize)]
struct Record {
    version: u32,
    task: Task,
    commands: Vec<ModuleConfig>,
    #[serde(default)]
    details: BTreeMap<String, String>,
    #[serde(default)]
    attempts: BTreeMap<String, u64>,
    #[serde(default)]
    agent: Option<crate::agent_workflow::AgentTask>,
    #[serde(default)]
    legacy: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    archive: Option<archive::ArchiveMetadata>,
    #[serde(default)]
    retention: Option<retention::Policy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    compatibility: Option<CompatibilityOrigin>,
}

#[derive(Clone, Deserialize, Serialize)]
struct CompatibilityOrigin {
    key: String,
    request: String,
}

struct SessionState {
    records: Vec<Record>,
    // 0: run; 1: pause at the next module boundary; 2: stop direct child.
    running: BTreeMap<String, Arc<AtomicU8>>,
}

struct Inner {
    state: Mutex<SessionState>,
    directory: Option<PathBuf>,
    // Held by every worker through Inner; prevents simultaneous native writers.
    _lock: Option<Arc<File>>,
    closing: AtomicBool,
    previews: Mutex<BTreeMap<String, crate::managed_preview::ManagedPreview>>,
    installations: Arc<crate::agent_installation::Manager>,
    codex_auth: Arc<crate::codex_auth::Manager>,
    input_reviews: Mutex<BTreeMap<String, Arc<AtomicU8>>>,
    chat_requests: Mutex<BTreeMap<String, Arc<Mutex<()>>>>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.installations.stop();
        self.codex_auth.stop();
    }
}

#[derive(Clone)]
pub struct Session(Arc<Inner>);

thread_local! {
    static CHAT_OPERATION_TASK: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

#[path = "native_archive.rs"]
mod archive;
#[path = "native_delete.rs"]
mod delete;
#[path = "native_restart.rs"]
mod restart;
#[path = "native_retention.rs"]
pub mod retention;

pub struct ControlListener {
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}
impl Drop for ControlListener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Session {
    fn run_chat_queue(&self, task_id: &str, run: &Path, control: &AtomicU8) {
        let session = self;
        let chat_key = format!("chat:{task_id}");
        loop {
            let intake = self.0.chat_requests.lock().unwrap().get(task_id).unwrap().clone();
            let guard = intake.lock().unwrap();
            if self.0.input_reviews.lock().unwrap().contains_key(task_id) && control.load(Ordering::Acquire) == 0 {
                drop(guard);
                thread::sleep(std::time::Duration::from_millis(50));
                continue;
            }
            let next = crate::agent_workflow::monitor_diagnosis::Failure::next_queued(run);
            let message = match next {
                Ok(Some(message)) => message,
                result => {
                    if let Err(error) = result {
                        let _ = save_json(&run.join("chat-queue-error.json"), &json!({"error":format!("对话队列读取失败：{error}")}));
                    }
                    self.0.input_reviews.lock().unwrap().remove(&chat_key);
                    return;
                }
            };
            if control.load(Ordering::Acquire) != 0 || self.is_shutting_down() {
                if let Err(error) = save_json(&message.directory.join("status.json"), &json!({"status":"failed","error":"对话已取消，排队消息与原始请求已保留"})) {
                    let _ = save_json(&run.join("chat-queue-error.json"), &json!({"error":format!("无法保存排队消息取消状态：{error}")}));
                    self.0.input_reviews.lock().unwrap().remove(&chat_key);
                    return;
                }
                continue;
            }
            let workspace_busy = self.0.state.lock().unwrap().running.contains_key(task_id);
            let message_directory = message.directory.clone();
            if let Err(error) = message.activate_chat(run, workspace_busy) {
                let saved = save_json(&message_directory.join("status.json"), &json!({"status":"failed","error":error}));
                let _ = save_json(&run.join("chat-queue-error.json"), &json!({"error":format!("对话出队失败：{error}；状态保存结果：{saved:?}")}));
                self.0.input_reviews.lock().unwrap().remove(&chat_key);
                return;
            }
            drop(guard);
            message.execute(run, control);
            CHAT_OPERATION_TASK.with(|current| *current.borrow_mut() = Some(task_id.to_owned()));
            let result = (|| -> Result<(), String> {
                let status_path = message_directory.join("status.json");
                let mut status: Value = serde_json::from_slice(&fs::read(&status_path).map_err(|error| error.to_string())?).map_err(|error| error.to_string())?;
                if status["status"] != "ready" || control.load(Ordering::Acquire) != 0 { return Ok(()); }
                let report: Value = serde_json::from_slice(&fs::read(message_directory.join("accepted-report.json")).map_err(|error| error.to_string())?).map_err(|error| error.to_string())?;
                let Some(operations) = report["diagnosis"]["task_operations"].as_array() else { return Ok(()); };
                let original: Value = serde_json::from_slice(&fs::read(message_directory.join("request.json")).map_err(|error|error.to_string())?).map_err(|error|error.to_string())?;
                let mut expected_revision = original["revision"].clone();
                let original_error = original["diagnosis"]["error"].as_str().unwrap_or("任务对话");
                let mut results = Vec::new();
                for (index, operation) in operations.iter().enumerate() {
                    if control.load(Ordering::Acquire) != 0 { return Err("任务操作已取消，原始回执已保留".into()); }
                    let action = operation["action"].as_str().ok_or("对话任务操作缺少action")?;
                    let mut payload = operation.get("payload").cloned().unwrap_or(json!({}));
                    if action == "review-input" {
                        payload.as_object_mut().ok_or("需求转入参数须为 JSON 对象")?.insert("id".into(), json!(crate::execution_evidence::digest(format!("{}:{index}", message_directory.display()).as_bytes())));
                    }
                    if matches!(action, "start" | "resume") && index + 1 != operations.len() {
                        return Err("启动或恢复任务须放在操作列表最后".into());
                    }
                    save_json(&message_directory.join("task-operation-pending.json"), &json!({"index":index,"action":action,"payload":payload})).map_err(|error| error.to_string())?;
                    let current = crate::agent_workflow::read(run)?;
                    let running = current.active_since.is_some() || session.0.state.lock().unwrap().running.contains_key(task_id);
                    let valid = original["operations_allowed"] == true && original["diagnosis"]["binding"] == json!(current.binding)
                        && original["diagnosis"]["call"] == current.calls
                        && crate::agent_workflow::monitor_diagnosis::Failure::read_mode(run, original_error, true)?.is_some_and(|failure| json!(failure.id) == expected_revision);
                    let outcome = if !valid || running && !matches!(action, "pause" | "stop" | "review-input") {
                        Err("任务版本或占用状态已变化，请基于当前状态重新发送操作要求".into())
                    } else { match action {
                        "start" | "resume" => session.start_task(&task_id, |_| {}).map(|_| json!({"started":true})),
                        "pause" | "stop" => session.control_task(&task_id, action).map(|_| json!({"saved":true})),
                        "task-chat" => Err("对话任务操作不能递归调用自身".into()),
                        _ => session.task_operation(&task_id, action, payload),
                    }};
                    let failed = outcome.is_err();
                    results.push(match outcome {
                        Ok(value) => json!({"action":action,"result":value}),
                        Err(error) => json!({"action":action,"error":error}),
                    });
                    status["task_operations"] = json!(results);
                    if failed {
                        status["status"] = json!("failed");
                        status["error"] = results.last().unwrap()["error"].clone();
                    }
                    status["requirements"] = json!(results.iter().map(|row| format!("任务操作 {} {}", row["action"], row.get("error").unwrap_or(&row["result"]))).collect::<Vec<_>>());
                    save_json(&status_path, &status).map_err(|error| error.to_string())?;
                    fs::remove_file(message_directory.join("task-operation-pending.json")).map_err(|error| error.to_string())?;
                    if failed { break; }
                    expected_revision = crate::agent_workflow::monitor_diagnosis::Failure::read_mode(run, original_error, true)?.ok_or("当前任务版本不可读")?.id.into();
                }
                Ok(())
            })();
            if let Err(error) = result {
                let _ = save_json(&message_directory.join("task-operation-error.json"), &json!({"error":error}));
                if let Ok(bytes) = fs::read(message_directory.join("status.json")) {
                    if let Ok(mut status) = serde_json::from_slice::<Value>(&bytes) {
                        status["error"] = json!(error);
                        status["status"] = json!("failed");
                        let _ = save_json(&message_directory.join("status.json"), &status);
                    }
                }
            }
            CHAT_OPERATION_TASK.with(|current| *current.borrow_mut() = None);
        }
    }

    fn task_chat(&self, task_id: &str, payload: &Value) -> Result<Value, String> {
        let action = payload["action"].as_str().unwrap_or("get");
        if !matches!(action, "get" | "send" | "cancel" | "create" | "delete" | "clear") {
            return Err("不支持此对话操作".into());
        }
        let directory = self.0.directory.as_ref().ok_or("对话需要持久化数据目录")?;
        let intake = self.0.chat_requests.lock().unwrap().entry(task_id.into()).or_insert_with(|| Arc::new(Mutex::new(()))).clone();
        let _intake = intake.lock().unwrap();
        let record = self.0.state.lock().unwrap().records.iter().find(|record| record.task.id == task_id).cloned().ok_or("任务不存在")?;
        let run = directory.join("native-runs").join(task_id);
        if record.legacy || record.agent.is_none() {
            return Err("AI 对话需要原生开发任务".into());
        }
        if !run.join("workflow.json").is_file() {
            if action == "get" {
                let mut view = crate::agent_workflow::monitor_diagnosis::Failure::latest_chat_history(&run, payload["session"].as_str())?;
                view["can_continue"] = json!(false);
                return Ok(view);
            }
            return Err("请先运行任务以初始化工作区，再使用 AI 对话".into());
        }
        let fallback = format!("任务状态 {:?}", record.task.status);
        let failure = crate::agent_workflow::monitor_diagnosis::Failure::read_mode(&run, &fallback, true)?
            .ok_or("当前工作流仍在执行，请稍后打开对话")?;
        let chat_key = format!("chat:{task_id}");
        let chat_busy = self.0.input_reviews.lock().unwrap().contains_key(&chat_key);
        let managing = matches!(action, "create" | "delete" | "clear");
        let session = if managing {
            if self.0.input_reviews.lock().unwrap().contains_key(task_id) || chat_busy { return Err("请等待 AI 分析结束再管理会话".into()); }
            failure.manage_chat(&run, payload)?["session"].as_str().unwrap_or("").to_owned()
        } else { payload["session"].as_str().unwrap_or("").to_owned() };
        let current_revision = failure.chat_history()?["revision"].clone();
        let catalog = crate::agent_workflow::monitor_diagnosis::Failure::chat_catalog(&run)?;
        let preferred = if (payload.get("session").is_some() || managing) && action != "clear" {
            catalog.iter().rev().find(|row| row["revision"] == current_revision).and_then(|row| row["id"].as_str())
        } else { None };
        let selected = if session.is_empty() { preferred.map(str::to_owned).unwrap_or_else(|| format!("{}/legacy", current_revision.as_str().unwrap_or(""))) } else { session };
        let selected_revision = selected.split('/').next().unwrap_or("");
        let chosen = if selected.ends_with("/legacy") && current_revision == selected_revision { failure.rebind_chat(&failure) } else { failure.chat_session(&selected)? };
        let mut view = chosen.chat_history()?;
        view["session"] = json!(selected);
        view["sessions"] = json!(catalog);
        view["read_only"] = json!(current_revision != selected_revision);
        view["current_revision"] = current_revision;
        view["can_continue"] = json!(true);
        if action == "send" && view["current_revision"] != payload["revision"] {
            return Err("任务故障版本已变化，请刷新对话后重新发送。".into());
        }
        if let Some(messages) = view["messages"].as_array_mut() {
            for row in messages {
                if row["status"] == "analyzing" && !chat_busy {
                    row["status"] = json!("failed");
                    row["error"] = json!("对话分析已中断，原始记录已保留，请重新发送。");
                    let folder = Path::new(row["logs"].as_str().ok_or("消息日志路径无效")?);
                    save_json(&folder.join("status.json"), &json!({"status":"failed","error":row["error"]})).map_err(|error|error.to_string())?;
                }
            }
        }
        view["busy"] = json!(chat_busy);
        if let Ok(bytes) = fs::read(run.join("chat-queue-error.json")) {
            view["queue_error"] = serde_json::from_slice::<Value>(&bytes).map_err(|error|error.to_string())?["error"].clone();
        }
        if managing { return Ok(view); }
        if action == "get" {
            if !chat_busy && view["queue_error"].is_null() && crate::agent_workflow::monitor_diagnosis::Failure::next_queued(&run)?.is_some() && !self.is_shutting_down() {
                let control = Arc::new(AtomicU8::new(0));
                self.0.input_reviews.lock().unwrap().insert(chat_key.clone(), control.clone());
                let session = self.clone(); let task_id = task_id.to_owned();
                thread::spawn(move || session.run_chat_queue(&task_id, &run, &control));
                view["busy"] = json!(true);
            }
            return Ok(view);
        }
        if action == "cancel" {
            let active = self.0.input_reviews.lock().unwrap();
            let control = active.get(&chat_key).ok_or("当前没有正在进行的任务对话")?;
            control.store(2, Ordering::Release);
            return Ok(json!({"cancel_requested":true}));
        }
        if self.is_shutting_down() {
            return Err("程序正在退出，对话尚未发送".into());
        }
        if failure.rebind_chat(&chosen).chat_prepare(payload)?.is_none() { return Ok(view); }
        if run.join("chat-queue-error.json").exists() { fs::remove_file(run.join("chat-queue-error.json")).map_err(|error|error.to_string())?; }
        if chat_busy {
            let mut result = chosen.chat_history()?;
            for key in ["session", "sessions", "read_only", "current_revision", "can_continue"] { result[key] = view[key].clone(); }
            result["busy"] = json!(true);
            return Ok(result);
        }
        let control = Arc::new(AtomicU8::new(0));
        self.0.input_reviews.lock().unwrap().insert(chat_key.clone(), control.clone());
        let session = self.clone();
        let task_id = task_id.to_owned();
        thread::spawn(move || session.run_chat_queue(&task_id, &run, &control));
        let mut result = chosen.chat_history()?;
        for key in ["revision", "session", "sessions", "read_only", "current_revision", "can_continue"] { result[key] = view[key].clone(); }
        let mut view = result;
        view["busy"] = json!(true);
        Ok(view)
    }

    // AM-CONTRACT MON3: Only a persisted failed AI task can start an advice call.
    fn monitor_diagnosis(&self, task_id: &str, action: &str) -> Result<Value, String> {
        let directory = self.0.directory.as_ref().ok_or("诊断需要持久化数据目录")?;
        if !matches!(action, "get" | "analyze" | "auto") {
            return Err("不支持此诊断操作".into());
        }
        if action == "auto" && !crate::native_supervision::diagnosis_enabled(directory, task_id)? {
            return Ok(json!({"status":"unavailable"}));
        }
        let state = self.0.state.lock().unwrap();
        let record = state.records.iter().find(|record| record.task.id == task_id).ok_or("任务不存在")?;
        if record.legacy || record.agent.is_none() || record.task.status != RunStatus::Failed
            || state.running.contains_key(task_id)
        {
            return Ok(json!({"status":"unavailable"}));
        }
        let run = directory.join("native-runs").join(task_id);
        let fallback = record.details.values().next().map(String::as_str).unwrap_or("");
        let Some(failure) = crate::agent_workflow::monitor_diagnosis::Failure::read(&run, fallback)? else {
            return Ok(json!({"status":"unavailable"}));
        };
        let mut active = self.0.input_reviews.lock().unwrap();
        let mut value = failure.view()?;
        if value["status"] == "analyzing" && !active.contains_key(task_id) {
            value["status"] = json!("failed");
            value["error"] = json!("诊断已中断，原始错误已保留，可手动重试。");
        }
        if action == "get" || action == "auto" && value["status"] != "idle" {
            return Ok(value);
        }
        if active.contains_key(task_id) || active.contains_key(&format!("chat:{task_id}")) {
            return if value["status"] == "analyzing" { Ok(value) } else { Err("当前任务已有 Reviewer 分析，请稍后再试".into()) };
        }
        if self.is_shutting_down() {
            return Err("程序正在退出，诊断尚未启动".into());
        }
        let control = Arc::new(AtomicU8::new(0));
        failure.start()?;
        value["status"] = json!("analyzing");
        value["error"] = Value::Null;
        active.insert(task_id.into(), control.clone());
        let session = self.clone();
        let task_id = task_id.to_owned();
        thread::spawn(move || {
            failure.execute(&run, &control);
            session.0.input_reviews.lock().unwrap().remove(&task_id);
        });
        Ok(value)
    }

    pub fn control_listener(
        &self,
        emit: impl FnMut(ModuleUpdate) + Clone + Send + 'static,
    ) -> ControlListener {
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let session = self.clone();
        let thread = thread::spawn(move || {
            let failed_tasks = {
                let state = session.0.state.lock().unwrap();
                state.records.iter()
                    .filter(|record| record.agent.is_some() && record.task.status == RunStatus::Failed)
                    .map(|record| record.task.id.clone()).collect::<Vec<_>>()
            };
            for task_id in failed_tasks {
                if let Err(error) = session.monitor_diagnosis(&task_id, "auto") {
                    eprintln!("任务 {task_id} 未启动失败诊断：{error}");
                }
            }
            let mut previous_error = String::new();
            let mut recovery_cursor = 0;
            let mut retention_at = std::time::Instant::now() - std::time::Duration::from_secs(60);
            let mut supervision_at = std::time::Instant::now() - std::time::Duration::from_secs(30);
            while !stopping.load(Ordering::Acquire) && !session.is_shutting_down() {
                if supervision_at.elapsed() >= std::time::Duration::from_secs(30) {
                    if let Some(directory) = &session.0.directory {
                        if let Err(error) =
                            crate::native_supervision::run_due(directory, jiff::Timestamp::now())
                        {
                            eprintln!("原生巡检保留上次结果：{error}");
                        }
                    }
                    supervision_at = std::time::Instant::now();
                }
                if retention_at.elapsed() >= std::time::Duration::from_secs(60) {
                    if let Some(directory) = &session.0.directory {
                        let _guard = session.0.state.lock().unwrap();
                        if let Err(error) =
                            retention::automatic(directory, &json!({"scope":"archives"}))
                        {
                            eprintln!("归档日志清理保留现场：{error}");
                        }
                    }
                    retention_at = std::time::Instant::now();
                }
                let errors: Vec<_> = [
                    session.poll_inputs(),
                    session.poll_continue(emit.clone()),
                    session.poll_waiting(&mut recovery_cursor, emit.clone()),
                ]
                .into_iter()
                .filter_map(Result::err)
                .collect();
                let error = errors.join("；");
                if !error.is_empty() && error != previous_error {
                    eprintln!("恢复请求：{error}");
                }
                previous_error = error;
                thread::sleep(std::time::Duration::from_millis(200));
            }
        });
        ControlListener {
            stop,
            thread: Some(thread),
        }
    }
    fn poll_inputs(&self) -> Result<(), String> {
        let Some(directory) = &self.0.directory else {
            return Ok(());
        };
        let mut state = self.0.state.lock().unwrap();
        let mut errors = Vec::new();
        for index in 0..state.records.len() {
            let record = &state.records[index];
            if record.legacy
                || record.agent.is_none()
                || state.running.contains_key(&record.task.id)
            {
                continue;
            }
            let id = record.task.id.clone();
            let result = (|| -> Result<(), String> {
                let run = directory.join("native-runs").join(&id);
                let inputs = crate::agent_workflow::pending_inputs(&run)?;
                let rows = inputs.as_array().ok_or("待处理需求记录无效")?;
                if rows.is_empty() {
                    return Ok(());
                }
                if crate::agent_workflow::final_delivery_pending_for_run(&run)? {
                    return Ok(());
                }
                let directions = rows.iter().any(|row| row["action"] == "directions");
                let applied = crate::agent_workflow::apply_saved_inputs(&run)?;
                let record = &mut state.records[index];
                if !applied
                    && (!directions
                        || matches!(
                            record.task.status,
                            RunStatus::Pending | RunStatus::Paused | RunStatus::Stopped
                        ))
                {
                    return Ok(());
                }
                record.agent = Some(crate::agent_workflow::read(&run)?.config);
                if directions || (applied && record.task.status == RunStatus::Succeeded) {
                    if !matches!(record.task.status, RunStatus::Paused | RunStatus::Stopped) {
                        record.task.status = RunStatus::Pending;
                    }
                    for module in &mut record.task.modules {
                        module.status = ModuleStatus::Pending;
                    }
                }
                self.persist(record)
            })();
            if let Err(error) = result {
                errors.push(format!("{id}：{error}"));
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("；"))
        }
    }
    /// Submit from a separate CLI while a console owns the session lock.
    /// Only the task owner applies these messages to the workflow journal.
    pub fn request_input(
        directory: &Path,
        task_id: &str,
        action: &str,
        payload: Value,
    ) -> Result<Value, String> {
        validate_id(task_id)?;
        let record: Record = serde_json::from_reader(
            File::open(
                directory
                    .join("native-tasks")
                    .join(format!("{task_id}.json")),
            )
            .map_err(message)?,
        )
        .map_err(message)?;
        if record.legacy || record.agent.is_none() {
            return Err("当前任务不是原生 AI 开发任务".into());
        }
        if payload.get("pause").is_some_and(|v| !v.is_boolean()) {
            return Err("保存后暂停须为布尔值".into());
        }
        if action == "queue" && payload["pause"] == true {
            return Err("后续队列不暂停当前交付".into());
        }
        let mut payload = payload;
        Self::resolve_input_attachments(directory, &mut payload)?;
        let mut result = crate::agent_workflow::submit_input(
            &directory.join("native-runs").join(task_id),
            action,
            &payload,
        )?;
        if payload["pause"] == true
            && matches!(record.task.status, RunStatus::Running | RunStatus::Pausing)
        {
            let control = directory
                .join("native-control")
                .join(format!("{task_id}.json"));
            match crate::control::read_control(control) {
                Err(error) => {
                    result["pause_error"] = json!(format!("需求已保存，无法读取暂停状态：{error}"))
                }
                Ok(Some(crate::control::ControlAction::Stop)) => {
                    result["pause_error"] = json!("任务正在停止，追加需求已保存")
                }
                Ok(_) => match Self::request_control(directory, task_id, "pause") {
                    Err(error) => {
                        result["pause_error"] =
                            json!(format!("需求已保存，暂停请求未成功：{error}"))
                    }
                    Ok(()) => result["pause_requested"] = json!(true),
                },
            }
        }
        Ok(result)
    }
    fn resolve_input_attachments(directory: &Path, payload: &mut Value) -> Result<(), String> {
        if let Some(ids) = payload.get("attachments") {
            let ids = ids.as_array().ok_or("附件编号须为数组")?;
            if ids.len() > 20 {
                return Err("最多添加 20 个附件".into());
            }
            let files: Vec<_> = ids
                .iter()
                .map(|id| {
                    crate::attachments::resolve(directory, id.as_str().ok_or("附件编号无效")?)
                })
                .collect::<Result<_, _>>()?;
            payload["attachment_paths"] = json!(files);
        }
        Ok(())
    }
    fn poll_continue(
        &self,
        emit: impl FnMut(ModuleUpdate) + Clone + Send + 'static,
    ) -> Result<(), String> {
        let Some(directory) = &self.0.directory else {
            return Ok(());
        };
        let tasks: Vec<_> = {
            let state = self.0.state.lock().unwrap();
            state
                .records
                .iter()
                .filter(|record| {
                    !record.legacy
                        && record.task.status != RunStatus::Succeeded
                        && !state.running.contains_key(&record.task.id)
                })
                .map(|record| {
                    (record.task.id.clone(), record.agent.as_ref().is_some_and(|agent| agent.managed_plan),
                    )
                })
                .collect()
        };
        let mut errors = Vec::new();
        for (id, managed_plan) in tasks {
            let result = (|| -> Result<(), String> {
                let path = directory.join("native-control").join(format!("{id}.json"));
                let claimed = path.with_extension("resume");
                let action = crate::control::read_control(&path).map_err(message)?;
                if action == Some(crate::control::ControlAction::Continue) {
                    match fs::rename(&path, &claimed) {
                        Ok(()) => {}
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                        Err(error) => return Err(message(error)),
                    }
                } else if !claimed.is_file() {
                    if action.is_none() && managed_plan && crate::agent_workflow::plan_approval::resume_requested(
                        &directory.join("native-runs").join(&id),
                    )? {
                        self.launch(&id, None, emit.clone(), true)?;
                    }
                    return Ok(());
                }
                if crate::control::read_control(&claimed).map_err(message)?
                    != Some(crate::control::ControlAction::Continue)
                {
                    match fs::hard_link(&claimed, &path) {
                        Ok(()) => {}
                        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                        Err(error) => return Err(message(error)),
                    }
                    fs::remove_file(claimed).map_err(message)?;
                    return Ok(());
                }
                if matches!(
                    crate::control::read_control(&path).map_err(message)?,
                    Some(crate::control::ControlAction::Pause | crate::control::ControlAction::Stop)
                ) {
                    fs::remove_file(claimed).map_err(message)?;
                    return Ok(());
                }
                match self.launch(&id, None, emit.clone(), true) {
                    Ok(_) => fs::remove_file(claimed).map_err(message)?,
                    Err(error) => {
                        if self.0.state.lock().unwrap().running.contains_key(&id) {
                            fs::remove_file(claimed).map_err(message)?;
                        } else {
                            return Err(error);
                        }
                    }
                }
                Ok(())
            })();
            if let Err(error) = result {
                errors.push(format!("{id}：{error}"));
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("；"))
        }
    }
    fn poll_waiting(
        &self,
        cursor: &mut usize,
        emit: impl FnMut(ModuleUpdate) + Clone + Send + 'static,
    ) -> Result<(), String> {
        let Some(directory) = &self.0.directory else {
            return Ok(());
        };
        let ids: Vec<_> = {
            let state = self.0.state.lock().unwrap();
            state
                .records
                .iter()
                .filter(|record| {
                    record.agent.is_some()
                        && !record.legacy
                        && matches!(
                            record.task.status,
                            RunStatus::Failed | RunStatus::Interrupted
                        )
                        && !state.running.contains_key(&record.task.id)
                })
                .map(|record| record.task.id.clone())
                .collect()
        };
        if ids.is_empty() {
            *cursor = 0;
            return Ok(());
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let mut errors = Vec::new();
        for offset in 0..ids.len().min(4) {
            let id = &ids[(*cursor + offset) % ids.len()];
            let run = directory.join("native-runs").join(id);
            let result = (|| -> Result<(), String> {
                let control = directory.join("native-control").join(format!("{id}.json"));
                if matches!(
                    crate::control::read_control(&control).map_err(message)?,
                    Some(
                        crate::control::ControlAction::Pause | crate::control::ControlAction::Stop
                    )
                ) {
                    return Ok(());
                }
                let Some(observed) = crate::native_wait::observe(&run, now)? else {
                    return Ok(());
                };
                {
                    let state = self.0.state.lock().unwrap();
                    if state.running.contains_key(id)
                        || !state.records.iter().any(|r| {
                            r.task.id == *id
                                && matches!(
                                    r.task.status,
                                    RunStatus::Failed | RunStatus::Interrupted
                                )
                        })
                    {
                        return Ok(());
                    }
                    if matches!(
                        crate::control::read_control(&control).map_err(message)?,
                        Some(
                            crate::control::ControlAction::Pause
                                | crate::control::ControlAction::Stop
                        )
                    ) {
                        return Ok(());
                    }
                    if !crate::native_wait::apply(&run, observed)? {
                        return Ok(());
                    }
                }
                if let Err(error) = self.launch(id, None, emit.clone(), true) {
                    crate::native_wait::launch_failed(&run, &error)?;
                    return Err(error);
                }
                Ok(())
            })();
            if let Err(error) = result {
                errors.push(format!("{id}：{error}"));
            }
        }
        *cursor = (*cursor + ids.len().min(4)) % ids.len();
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("；"))
        }
    }
    pub fn log_file(
        &self,
        task_id: &str,
        module_id: &str,
        attempt: u64,
        stream: &str,
    ) -> Result<PathBuf, String> {
        let state = self.0.state.lock().unwrap();
        let record = state
            .records
            .iter()
            .find(|row| row.task.id == task_id)
            .ok_or("任务不存在")?;
        log_location(
            self.0.directory.as_ref().ok_or("日志需要持久化数据目录")?,
            record,
            module_id,
            attempt,
            stream,
        )
    }
    /// Read a persisted history view while another console owns the write lock.
    pub fn inspect_history(
        directory: &std::path::Path,
        id: &str,
        action: &str,
        payload: &Value,
    ) -> Result<Value, String> {
        validate_id(id)?;
        if !["business-progress", "git-record", "audit-history"].contains(&action)
            || payload
                .get("apply")
                .is_some_and(|v| *v != false && !v.is_null())
        {
            return Err("此入口仅支持只读业务进度、提交详情与审计预览".into());
        }
        let path = directory.join("native-tasks").join(format!("{id}.json"));
        if path.ancestors().any(std::path::Path::is_symlink) {
            return Err("任务记录路径包含符号链接".into());
        }
        let info = fs::metadata(&path).map_err(message)?;
        if !info.is_file() || info.len() > 16 * 1024 * 1024 {
            return Err("任务记录不是普通文件或超过 16 MiB".into());
        }
        let record: Record =
            serde_json::from_reader(File::open(path).map_err(message)?).map_err(message)?;
        if record.version != 1 || record.task.id != id {
            return Err("任务记录的版本或编号不一致".into());
        }
        if record.legacy {
            return match action {
                "business-progress" => crate::legacy_audit::business(directory, id),
                "git-record" => crate::legacy_audit::record(directory, id, payload),
                _ => crate::legacy_audit::maintain(directory, id, payload),
            };
        }
        if record.agent.is_none() {
            return Err("此任务没有原生业务交付记录".into());
        }
        crate::agent_workflow::manage(&directory.join("native-runs").join(id), action, payload)
    }
    pub fn inspect(directory: &Path) -> Result<Value, String> {
        let root = directory.join("native-tasks");
        let mut tasks = Vec::new();
        if root.is_dir() {
            for entry in fs::read_dir(root).map_err(message)? {
                let path = entry.map_err(message)?.path();
                if path.extension().is_none_or(|ext| ext != "json") {
                    continue;
                }
                let record: Record =
                    serde_json::from_reader(File::open(path).map_err(message)?).map_err(message)?;
                let mut view = serde_json::to_value(&record.task).map_err(message)?;
                if record.agent.is_some() {
                    view["kind"] = json!("agent");
                    match crate::agent_workflow::progress(
                        &directory.join("native-runs").join(&record.task.id),
                    ) {
                        Ok(progress) => view["workflow"] = progress,
                        Err(error) => view["workflow_error"] = json!(error),
                    }
                }
                if record.legacy {
                    view["kind"] = json!("legacy");
                }
                tasks.push(view);
            }
        }
        tasks.sort_by_key(|row| row["id"].as_str().unwrap_or("").to_owned());
        Ok(json!(tasks))
    }
    pub fn request_control(directory: &Path, task_id: &str, action: &str) -> Result<(), String> {
        validate_id(task_id)?;
        if !["pause", "stop", "continue"].contains(&action) {
            return Err("未知任务控制操作".into());
        }
        if !directory
            .join("native-tasks")
            .join(format!("{task_id}.json"))
            .is_file()
        {
            return Err("任务不存在".into());
        }
        if action == "continue" {
            let record: Record = serde_json::from_reader(
                File::open(
                    directory
                        .join("native-tasks")
                        .join(format!("{task_id}.json")),
                )
                .map_err(message)?,
            )
            .map_err(message)?;
            if matches!(
                record.task.status,
                RunStatus::Running | RunStatus::Succeeded
            ) {
                return Ok(());
            }
        }
        let root = directory.join("native-control");
        fs::create_dir_all(&root).map_err(message)?;
        save_json(
            &root.join(format!("{task_id}.json")),
            &json!({"action":action}),
        )
        .map_err(message)
    }
    pub fn service_operation(&self, action: &str, payload: Value) -> Result<Value, String> {
        use crate::providers::{
            discover_providers, probe_version, public_settings, save_settings, DiscoveryOptions,
            ProviderAvailability,
        };
        let directory = self.0.directory.as_ref().ok_or("需要 --data-dir")?;
        let settings = directory.join("agent-settings.json");
        let mut options = DiscoveryOptions::from_environment();
        options.settings_path = Some(settings.clone());
        if [
            "archives",
            "archive-detail",
            "archive-log",
            "restore-task",
            "delete-archive",
            "delete-preview",
        ]
        .contains(&action)
        {
            return self.archive_operation(action, &payload);
        }
        match action {
            "project-history" => crate::native_project_history::operate(directory, &payload),
            "project-directory-search" => crate::project_directories::search(&payload),
            "project-directories" => {
                let path = payload["path"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .map(PathBuf::from)
                    .unwrap_or(std::env::current_dir().map_err(|e| e.to_string())?);
                let path = path
                    .canonicalize()
                    .map_err(|e| format!("无法打开目录：{e}"))?;
                if !path.is_dir() {
                    return Err("请选择目录".into());
                }
                let mut children = std::fs::read_dir(&path)
                    .map_err(|e| e.to_string())?
                    .filter_map(Result::ok)
                    .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                    .map(|e| json!({"name":e.file_name().to_string_lossy(),"path":e.path()}))
                    .collect::<Vec<_>>();
                children.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
                Ok(
                    json!({"path":path,"parent":path.parent(),"directories":children,"git":path.join(".git").exists()}),
                )
            }
            "mcp-settings" | "mcp-save" | "mcp-delete" | "mcp-tools" | "mcp-call"
            | "mcp-discover" | "mcp-import" => crate::mcp::service(directory, action, &payload),
            "supervision" => {
                let task = payload
                    .get("task_id")
                    .map(|value| value.as_str().ok_or("任务编号无效"))
                    .transpose()?;
                if let Some(id) = task {
                    validate_id(id)?;
                    if !self
                        .0
                        .state
                        .lock()
                        .unwrap()
                        .records
                        .iter()
                        .any(|record| record.task.id == id)
                    {
                        return Err("任务不存在或已归档".into());
                    }
                }
                crate::native_supervision::operate(directory, task, &payload)
            }
            "acceptance-scan" => {
                let request = serde_json::from_value(payload).map_err(message)?;
                Ok(json!(crate::project_checks::scan(&request)?))
            }
            "acceptance-preflight" => {
                let request =
                    serde_json::from_value(payload["request"].clone()).map_err(message)?;
                let selection =
                    serde_json::from_value(payload["selection"].clone()).map_err(message)?;
                crate::project_checks::preflight(&request, &selection)
            }
            "legacy-import" => {
                let source = crate::legacy_import::source(&payload)?;
                let (id, snapshot) = crate::legacy_import::snapshot(&source, directory)?;
                let mut state = self.0.state.lock().unwrap();
                if !state.records.iter().any(|record| record.task.id == id) {
                    let name = snapshot["requirement"]
                        .as_str()
                        .unwrap_or("旧版任务")
                        .lines()
                        .next()
                        .unwrap_or("旧版任务")
                        .chars()
                        .take(100)
                        .collect();
                    let record = Record {
                        version: 1,
                        task: Task {
                            id: id.clone(),
                            name,
                            status: RunStatus::Stopped,
                            modules: vec![],
                        },
                        commands: vec![],
                        details: BTreeMap::new(),
                        attempts: BTreeMap::new(),
                        agent: None,
                        legacy: true,
                        archive: None,
                        retention: None,
                        compatibility: None,
                    };
                    self.persist(&record)?;
                    state.records.push(record);
                }
                Ok(json!({"id":id,"read_only":true,"native_acceptance":false}))
            }
            "legacy-continue" => {
                let id = payload["task_id"].as_str().ok_or("缺少旧任务编号")?;
                let old = crate::legacy_import::prepare_continuation(directory, id)?;
                let input: CreateTask =
                    serde_json::from_value(payload["input"].clone()).map_err(message)?;
                input
                    .agent
                    .as_ref()
                    .ok_or("继续旧任务须配置原生角色与目标工作区")?;
                self.create_task_with_legacy(input, Some(old), None)
            }
            "compatibility-create" => {
                let source = Path::new(
                    payload["run_dir"].as_str().ok_or("缺少兼容运行目录")?,
                )
                .canonicalize()
                .map_err(message)?;
                if !source.is_dir() {
                    return Err("兼容运行目录必须存在".into());
                }
                let key = crate::execution_evidence::digest(source.to_string_lossy().as_bytes());
                let request = crate::execution_evidence::digest(
                    json!([payload["legacy"], payload["input"]]).to_string().as_bytes(),
                );
                let mut input: CreateTask =
                    serde_json::from_value(payload["input"].clone()).map_err(message)?;
                let agent = input
                    .agent
                    .as_mut()
                    .ok_or("兼容运行需要原生角色任务配置")?;
                let legacy = if payload["legacy"] == true {
                    let (id, _) = crate::legacy_import::snapshot(&source, directory)?;
                    let snapshot = crate::legacy_import::prepare_continuation(directory, &id)?;
                    let saved = &snapshot["state"];
                    if let Some(root) = saved["cwd"].as_str() {
                        if Path::new(root).canonicalize().map_err(message)?
                            != agent.cwd.canonicalize().map_err(message)?
                        {
                            return Err("原生续接工作区与旧任务工作区不同".into());
                        }
                    }
                    let usage = &saved["usage"];
                    if let Some(limit) = usage["max_agent_calls"].as_u64().filter(|&n| n > 0) {
                        agent.max_agent_calls = agent.max_agent_calls.min(limit);
                    }
                    if let Some(limit) = usage["max_runtime_s"].as_f64().filter(|&n| n > 0.0) {
                        agent.max_runtime_seconds = agent.max_runtime_seconds.min(limit.ceil() as u64);
                    }
                    if let Some(checks) = saved["checks"].as_array() {
                        for (index, command) in checks.iter().enumerate() {
                            let id = format!("check:{}", index + 1);
                            let command = command.as_str().ok_or("旧任务检查命令无效")?;
                            if agent.checks.get(&id).is_some_and(|current| current != command) {
                                return Err(format!("原生续接配置与旧任务检查 {id} 冲突"));
                            }
                            agent
                                .checks
                                .entry(id)
                                .or_insert_with(|| command.to_owned());
                        }
                    }
                    Some(snapshot)
                } else if payload["legacy"] == false {
                    None
                } else {
                    return Err("兼容运行须明确是否导入旧检查点".into());
                };
                self.create_task_with_legacy(
                    input, legacy, Some(CompatibilityOrigin { key, request }),
                )
            }
            "attachments-upload" => crate::attachments::upload(directory, &payload),
            "doctor" => crate::native_doctor::inspect(directory, &payload),
            "config" | "agents" | "agents-discover" => {
                let discovered = discover_providers(&options).map_err(message)?;
                let mut agents = serde_json::Map::new();
                for (name, available) in &discovered {
                    let view = match available {
                        ProviderAvailability::Available(path) => {
                            json!({"available":true,"executable":path})
                        }
                        ProviderAvailability::Missing => json!({"available":false}),
                    };
                    agents.insert((*name).into(), view);
                }
                if action == "agents-discover" {
                    return Ok(
                        json!({"providers":agents,"settings":public_settings(&settings).map_err(message)?,"processes_started":0,"model_calls":0}),
                    );
                }
                Ok(
                    json!({"data_dir":directory,"providers":agents,"settings":public_settings(&settings).map_err(message)?,"agent_catalog":crate::providers::model_catalog(&options,&discovered,&std::env::current_dir().unwrap_or_else(|_|directory.to_path_buf())),"version":env!("CARGO_PKG_VERSION")}),
                )
            }
            "agents-auth-status" | "agents-auth-job" | "agents-auth-cancel" | "agents-login" | "agents-logout" | "agents-test" => self.0.codex_auth.operate(directory, action, &payload, self.0._lock.clone()),
            "agents-save" => Ok(json!(save_settings(&settings, &payload).map_err(message)?)),
            "agents-profile" => crate::providers::editable_profile(
                &settings,
                payload["provider"].as_str().ok_or("缺少执行器类型")?,
            )
            .map_err(message),
            "agents-install" => self.0.installations.start(
                directory,
                payload["provider"].as_str().ok_or("缺少执行器类型")?,
                self.0._lock.clone(),
            ),
            "agents-installations" => self.0.installations.list(directory, &payload),
            "agents-probe" => {
                let name = payload["provider"].as_str().ok_or("缺少执行器名称")?;
                let discovered = discover_providers(&options).map_err(message)?;
                let available = discovered.get(name).ok_or("未知执行器")?;
                match probe_version(available, directory).map_err(message)? {
                    Some(probe) => Ok(
                        json!({"success":probe.status.success(),"completion":format!("{:?}",probe.completion),"stdout":crate::diagnostic_redaction::redact(&String::from_utf8_lossy(&probe.stdout)),"stderr":crate::diagnostic_redaction::redact(&String::from_utf8_lossy(&probe.stderr))}),
                    ),
                    None => Err("执行器不存在".into()),
                }
            }
            "retention-settings" => retention::settings(directory, &payload),
            "retention-preview" => retention::preview(directory, &payload),
            "retention-apply" => retention::execute(directory, &payload),
            "resources" => crate::native_resources::snapshot(directory),
            "overview" => Ok(
                json!({"tasks":self.list_tasks(),"active":self.0.state.lock().unwrap().running.len()}),
            ),
            "experience" => {
                let path = directory.join("experience.json");
                let lock = OpenOptions::new()
                    .create(true)
                    .truncate(false)
                    .write(true)
                    .open(directory.join("experience.lock"))
                    .map_err(message)?;
                lock.lock().map_err(message)?;
                let mut entries: Vec<Value> = if path.is_file() {
                    serde_json::from_reader(File::open(&path).map_err(message)?).map_err(message)?
                } else {
                    vec![]
                };
                if let Some(text) = payload.get("text").and_then(Value::as_str) {
                    if text.trim().is_empty() || text.len() > 16000 {
                        return Err("修复经验须为 1–16000 字节".into());
                    }
                    entries.push(json!({"text":text,"at":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs(),"evidence":payload.get("evidence").cloned().unwrap_or(json!([]))}));
                    save_json(&path, &entries).map_err(message)?;
                }
                Ok(json!({"entries":entries}))
            }
            _ => Err("未知服务操作".into()),
        }
    }
    pub fn task_operation(
        &self,
        task_id: &str,
        action: &str,
        payload: Value,
    ) -> Result<Value, String> {
        validate_id(task_id)?;
        if action == "task-chat" {
            return self.task_chat(task_id, &payload);
        }
        if action == "monitor-diagnosis" {
            return self.monitor_diagnosis(task_id, payload["action"].as_str().unwrap_or("get"));
        }
        if action == "cancel-input-review" {
            let reviews = self.0.input_reviews.lock().unwrap();
            let control = reviews.get(task_id).ok_or("当前没有正在分析的需求")?;
            control.store(2, Ordering::Release);
            return Ok(json!({"cancel_requested":true}));
        }
        if action == "review-input" || action == "retry-input-review" {
            let state = self.0.state.lock().unwrap();
            if self.is_shutting_down() {
                return Err("程序正在退出，需求未提交".into());
            }
            let record = state
                .records
                .iter()
                .find(|r| r.task.id == task_id && r.agent.is_some() && !r.legacy)
                .ok_or("当前任务不是原生开发任务")?;
            let directory = self.0.directory.as_ref().ok_or("需求分析需要持久化目录")?;
            let run = directory.join("native-runs").join(&record.task.id);
            let mut active = self.0.input_reviews.lock().unwrap();
            if active.contains_key(&format!("chat:{task_id}"))
                && !CHAT_OPERATION_TASK.with(|current| current.borrow().as_deref() == Some(task_id)) {
                return Err("任务对话正在分析，请等待结束后再提交需求".into());
            }
            if let Some(saved) = crate::agent_workflow::input_review::queued(&run, &payload)? {
                return Ok(saved);
            }
            if active.contains_key(task_id) {
                return Err("Reviewer 正在分析上一条需求，请等待结果后继续提交".into());
            }
            let mut payload = payload;
            Self::resolve_input_attachments(directory, &mut payload)?;
            let (id, lock) = crate::agent_workflow::input_review::prepare(&run, &payload)?;
            crate::agent_workflow::input_review::mark_analyzing(&run, &id)?;
            let control = Arc::new(AtomicU8::new(0));
            active.insert(task_id.into(), control.clone());
            let session = self.clone();
            let task_id = task_id.to_owned();
            let saved_id = id.clone();
            thread::spawn(move || {
                let outcome =
                    crate::agent_workflow::input_review::execute(&run, &saved_id, &control);
                let mut active = session.0.input_reviews.lock().unwrap();
                if let Ok(outcome) = outcome {
                    let _ = outcome.publish();
                }
                drop(lock);
                active.remove(&task_id);
            });
            return Ok(json!({"saved":true,"status":"analyzing","id":id}));
        }
        if action == "supervision" {
            let mut payload = payload;
            payload
                .as_object_mut()
                .ok_or("巡检操作须为对象")?
                .insert("task_id".into(), json!(task_id));
            let value = self.service_operation("supervision", payload.clone())?;
            if payload["action"] == "diagnosis" && payload["enabled"] == true {
                let _ = self.monitor_diagnosis(task_id, "auto");
            }
            return Ok(value);
        }
        let mut state = self.0.state.lock().unwrap();
        let index = state
            .records
            .iter()
            .position(|record| record.task.id == task_id)
            .ok_or("任务不存在")?;
        let directory = self
            .0
            .directory
            .as_ref()
            .ok_or("此操作需要持久化数据目录")?;
        let run = directory.join("native-runs").join(task_id);
        if action == "task-directory" {
            let record = &state.records[index];
            let (project, workspace) = if record.agent.is_some() && !record.legacy {
                let workflow = crate::agent_workflow::read(&run)?;
                let repo = workflow.repository("main")?;
                let project = workflow
                    .directory_project
                    .map(|project| project.path)
                    .unwrap_or(repo.source_root);
                (Some(project), repo.workspace.is_dir().then_some(repo.workspace),
                )
            } else {
                let mut directories = record.commands.iter().map(|command| &command.cwd);
                let first = directories.next();
                (first.filter(|first| directories.all(|cwd| cwd == *first)).cloned(), None,
                )
            };
            if let Some(which) = payload.get("open") {
                let path = match which.as_str() {
                    Some("project") => project.as_deref(),
                    Some("workspace") => workspace.as_deref(),
                    _ => return Err("目录类型须为 project 或 workspace".into()),
                };
                crate::project_directories::open(path.ok_or("当前任务没有可打开的对应目录")?)?;
            }
            return Ok(json!({
                "project":project.as_deref().map(crate::paths::external_path),
                "workspace":workspace.as_deref().map(crate::paths::external_path),
            }));
        }
        if action == "recovery-followup" {
            if state.records[index].agent.is_none() || state.records[index].legacy {
                return Err("持续跟踪适用于原生 AI 任务".into());
            }
            return crate::native_followup::operate(&run, &payload);
        }
        if [
            "delete",
            "cleanup",
            "archive",
            "workspace-cleanup",
            "roles",
            "budget",
            "replan-recovery",
            "retry-report",
            "execution-settings",
            "directions",
            "queue",
            "retention-apply",
            "checks",
            "queue-remove",
            "queue-move",
            "approve-plan",
            "approve-module",
            "resume-wait",
            "grant-attempt",
            "cache-cleanup",
            "audit-history",
        ]
        .contains(&action)
            && {
                let active = self.0.input_reviews.lock().unwrap();
                (active.contains_key(task_id) || active.contains_key(&format!("chat:{task_id}")))
                    && CHAT_OPERATION_TASK.with(|current| current.borrow().as_deref() != Some(task_id))
            }
        {
            return Err("AI 正在分析此任务，请等待分析结束后再修改或清理任务".into());
        }
        if action == "retention-settings" {
            return retention::task_settings(self, &mut state.records[index], &payload);
        }
        if action == "retention-preview" {
            return retention::preview(directory, &json!({"task_id":task_id}));
        }
        if action == "retention-apply" {
            let mut request = payload;
            request
                .as_object_mut()
                .ok_or("清理请求须为对象")?
                .insert("task_id".into(), json!(task_id));
            return retention::execute(directory, &request);
        }
        if action == "doctor" {
            return crate::native_doctor::inspect(
                directory,
                &if state.records[index].agent.is_some() {
                    json!({"task_id":task_id})
                } else {
                    state.records[index]
                        .commands
                        .first()
                        .map(|c| json!({"cwd":c.cwd}))
                        .unwrap_or_else(|| json!({}))
                },
            );
        }
        if [
            "preview-start",
            "preview-stop",
            "preview-status",
            "preview-open",
        ]
        .contains(&action)
        {
            let preview_directory = directory.join("native-previews").join(task_id);
            let starting = action == "preview-start";
            let preferences = if starting {
                Some(crate::managed_preview::Preferences::merge(
                    &preview_directory,
                    &payload,
                )?)
            } else {
                None
            };
            let paths = if let Some(prefs) = &preferences {
                let record = &state.records[index];
                let (project, base) = if record.agent.is_some() {
                    let workflow = crate::agent_workflow::read(&run)?;
                    let repo = workflow.repository(&prefs.repository)?;
                    (
                        if repo.workspace.is_dir() {
                            repo.workspace
                        } else {
                            repo.source_root.clone()
                        },
                        repo.source_root,
                    )
                } else {
                    if prefs.repository != "main" {
                        return Err("命令任务仅有 main 预览仓库".into());
                    }
                    let project = record
                        .commands
                        .first()
                        .ok_or("此任务没有可预览的项目")?
                        .cwd
                        .clone();
                    (project.clone(), project)
                };
                let root = crate::native_preview::project_root(&project, &prefs.directory)?;
                let fallback = base.join(&prefs.directory);
                Some((base, root, fallback))
            } else {
                None
            };
            drop(state);
            let mut previews = self.0.previews.lock().unwrap();
            if action == "preview-stop" {
                previews.remove(task_id);
                let mut value = crate::managed_preview::idle(&preview_directory)?;
                value["status"] = json!("idle");
                value["running"] = json!(false);
                value["url"] = Value::Null;
                value["message"] = json!("");
                if preview_directory.is_dir() {
                    save_json(&preview_directory.join("state.json"), &value).map_err(message)?;
                }
                return Ok(value);
            }
            if self.is_shutting_down() {
                return Err("控制台正在关闭，无法启动预览".into());
            }
            if let Some(prefs) = preferences {
                if let Some(existing) = previews.get(task_id).filter(|p| p.same(&prefs)) {
                    let value = existing.status();
                    if value["status"] == "starting" || value["status"] == "ready" {
                        return Ok(value);
                    }
                }
                previews.remove(task_id);
                let (base, root, fallback) = paths.unwrap();
                let preview = crate::managed_preview::ManagedPreview::start(
                    &preview_directory,
                    &base,
                    &root,
                    &fallback,
                    prefs,
                )?;
                previews.insert(task_id.into(), preview);
            }
            let value = previews
                .get(task_id)
                .map(|p| p.status())
                .map(Ok)
                .unwrap_or_else(|| crate::managed_preview::idle(&preview_directory))?;
            if action == "preview-open" {
                if value["status"] != "ready" {
                    return Err("预览尚未就绪，请先启动并检查状态".into());
                }
                crate::native_preview::open(value["url"].as_str().ok_or("预览地址无效")?)?;
            }
            return Ok(value);
        }
        if state.records[index].legacy
            && ["business-progress", "git-record", "audit-history"].contains(&action)
        {
            return match action {
                "business-progress" => crate::legacy_audit::business(directory, task_id),
                "git-record" => crate::legacy_audit::record(directory, task_id, &payload),
                _ => crate::legacy_audit::maintain(directory, task_id, &payload),
            };
        }
        if action == "audit-history" {
            if state.records[index].agent.is_none() {
                return Err("此任务没有原生 Git 审计记录".into());
            }
            if payload["apply"] == true && state.running.contains_key(task_id) {
                return Err("请先暂停或停止任务，再修改审计引用".into());
            }
            return crate::agent_workflow::manage(&run, action, &payload);
        }
        if [
            "recovery-status",
            "detail",
            "progress",
            "history",
            "delivery-manifest",
            "resource-usage",
            "report-draft",
            "plan-approval",
            "publication-queue",
            "history-evaluate",
            "design-artifacts",
            "design-preview",
            "business-progress",
            "git-record",
        ]
        .contains(&action)
        {
            if action == "delivery-manifest"
                && (state.records[index].legacy || state.records[index].agent.is_none())
            {
                return Err("此任务没有原生交付清单".into());
            }
            if state.records[index].legacy {
                return crate::legacy_import::read(directory, task_id);
            }
            if state.records[index].agent.is_some() {
                let mut result = crate::agent_workflow::manage(&run, action, &payload)?;
                if action == "report-draft" {
                    result["can_edit"] = json!(!state.running.contains_key(task_id));
                }
                return Ok(result);
            }
            return serde_json::to_value(&state.records[index]).map_err(message);
        }
        if action == "log-history" {
            let module = payload["module_id"].as_str().ok_or("缺少模块编号")?;
            validate_id(module)?;
            if !state.records[index]
                .task
                .modules
                .iter()
                .any(|m| m.id == module)
            {
                return Err("模块不存在".into());
            }
            let root = directory.join("native-logs").join(task_id).join(module);
            let mut attempts = Vec::new();
            if root.is_dir() {
                for entry in fs::read_dir(root).map_err(message)? {
                    let entry = entry.map_err(message)?;
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if !entry.file_type().map_err(message)?.is_file() {
                        continue;
                    }
                    if !name.split_once('.').is_some_and(|(n, stream)| {
                        n.parse::<u64>().is_ok_and(|n| n > 0)
                            && ["stdout", "stderr"].contains(&stream)
                    }) {
                        continue;
                    }
                    attempts.push(
                        json!({"file":name,"bytes":entry.metadata().map_err(message)?.len(),"discarded_bytes":retention::dropped(&entry.path())?}),
                    );
                }
            }
            attempts.sort_by_key(|row| row["file"].as_str().unwrap_or("").to_owned());
            return Ok(json!({"files":attempts}));
        }
        if action == "read-log" || action == "export-log" {
            let module = payload["module_id"].as_str().ok_or("缺少模块编号")?;
            let attempt = payload["attempt"].as_u64().ok_or("缺少日志尝试编号")?;
            let stream = payload["stream"].as_str().ok_or("缺少日志流名称")?;
            let path = log_location(directory, &state.records[index], module, attempt, stream)?;
            if action == "export-log" {
                let destination =
                    PathBuf::from(payload["destination"].as_str().ok_or("缺少导出目标文件")?);
                if !destination.is_absolute() || destination.ancestors().any(Path::is_symlink) {
                    return Err("导出目标须为不含符号链接的绝对路径".into());
                }
                let mut target = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&destination)
                    .map_err(message)?;
                std::io::copy(&mut File::open(&path).map_err(message)?, &mut target)
                    .map_err(message)?;
                target.sync_all().map_err(message)?;
                return Ok(
                    json!({"destination":destination,"discarded_bytes":retention::dropped(&path)?}),
                );
            }
            return retention::read_log(&path, &payload);
        }
        let live_input = ["directions", "queue"].contains(&action);
        if action == "deployment-status" {
            return crate::deployment_approval::operation(&run, action, &payload);
        }
        if state.running.contains_key(task_id) && !live_input {
            return Err("请先暂停或停止任务，再修改执行配置".into());
        }
        if action.starts_with("deployment-") {
            if state.records[index].agent.is_none() || state.records[index].task.status != RunStatus::Succeeded {
                return Err("部署审批仅适用于已完成独立验收的原生任务".into());
            }
            return crate::deployment_approval::operation(&run, action, &payload);
        }
        if action == "activate" || action == "rollback" {
            if state.records[index].agent.is_none()
                || state.records[index].task.status != RunStatus::Succeeded
            {
                return Err("只能激活已完成独立接收的原生任务产物".into());
            }
            return if action == "activate" && payload.get("guardian_dir").is_some() {
                let request: crate::native_service_upgrade::ServiceUpgrade =
                    serde_json::from_value(payload).map_err(message)?;
                request.submit(&run)
            } else if action == "activate" {
                crate::native_activation::activate(&run, &payload)
            } else {
                crate::native_activation::rollback(&run)
            };
        }
        if action == "delete" || action == "cleanup" {
            let record = state.records[index].clone();
            return self.delete_task(&mut state, record, None);
        }
        if action == "archive" {
            return self.archive_task(&mut state, index, action);
        }
        if action == "workspace-cleanup" {
            if state.records[index].task.status != RunStatus::Succeeded {
                return Err("只清理已经完成交付的工作副本".into());
            }
            if state.records[index].agent.is_none() {
                return Ok(json!({"removed":false}));
            }
            return crate::agent_workflow::cleanup_completed(&run);
        }
        if state.records[index].agent.is_none() {
            return Err("当前任务不是 AI 开发任务".into());
        }
        let mut payload = payload;
        if live_input {
            Self::resolve_input_attachments(directory, &mut payload)?;
        }
        if live_input {
            if payload
                .get("pause")
                .is_some_and(|value| !value.is_boolean())
            {
                return Err("保存后暂停须为布尔值".into());
            }
            if action == "queue" && payload["pause"] == true {
                return Err("后续队列不暂停当前交付".into());
            }
        }
        if live_input && state.running.contains_key(task_id) {
            if action == "directions" && payload["require_idle"] == true {
                return Err("任务已经开始运行。请先暂停或停止，再应用补充需求并继续开发。".into());
            }
            let mut result = crate::agent_workflow::submit_input(&run, action, &payload)?;
            if payload["pause"] == true {
                let control = state.running.get(task_id).unwrap();
                if self.control_signal(task_id, control) == 2 {
                    result["pause_error"] = json!("任务正在停止，追加需求已保存");
                } else if let Err(error) = Self::request_control(directory, task_id, "pause") {
                    result["pause_error"] = json!(format!("需求已保存，暂停请求未成功：{error}"));
                } else {
                    control.store(1, Ordering::Release);
                    state.records[index].task.status = RunStatus::Pausing;
                    if let Err(error) = self.persist(&state.records[index]) {
                        result["pause_error"] =
                            json!(format!("已请求暂停，任务状态保存失败：{error}"));
                    }
                    result["pause_requested"] = json!(true);
                }
            }
            return Ok(result);
        }
        let result = crate::agent_workflow::manage(&run, action, &payload)?;
        state.records[index].agent = Some(crate::agent_workflow::read(&run)?.config);
        if action == "directions" && !crate::agent_workflow::final_delivery_pending_for_run(&run)?
            || (action == "queue" && state.records[index].task.status == RunStatus::Succeeded)
        {
            state.records[index].task.status = RunStatus::Pending;
            for module in &mut state.records[index].task.modules {
                module.status = ModuleStatus::Pending;
            }
        }
        self.persist(&state.records[index])?;
        Ok(result)
    }
    pub fn load(paths: &[PathBuf], configs: Vec<ModuleConfig>) -> Result<Self, String> {
        Self::build(paths, configs, None)
    }
    pub fn is_shutting_down(&self) -> bool {
        self.0.closing.load(Ordering::Acquire)
    }
    pub fn resume_interrupted(
        &self,
        emit: impl FnMut(ModuleUpdate) + Clone + Send + 'static,
    ) -> Result<usize, String> {
        self.resume_interrupted_tasks(true, emit)
    }

    pub fn resume_managed_interrupted(
        &self,
        emit: impl FnMut(ModuleUpdate) + Clone + Send + 'static,
    ) -> Result<usize, String> {
        self.resume_interrupted_tasks(false, emit)
    }

    fn resume_interrupted_tasks(
        &self,
        include_unmanaged: bool,
        emit: impl FnMut(ModuleUpdate) + Clone + Send + 'static,
    ) -> Result<usize, String> {
        let tasks: Vec<_> = {
            let state = self.0.state.lock().unwrap();
            state
                .records
                .iter()
                .filter(|row| {
                    row.task.status == RunStatus::Interrupted
                    && row.agent.as_ref().is_some_and(|config| include_unmanaged || config.managed_plan)
                })
                .map(|row| row.task.id.clone())
                .collect()
        };
        let mut resumed = 0;
        let mut errors = Vec::new();
        for task in tasks {
            if let Some(directory) = &self.0.directory {
                let control = match crate::control::read_control(
                    directory
                        .join("native-control")
                        .join(format!("{task}.json")),
                ) {
                    Ok(control) => control,
                    Err(error) => {
                        errors.push(format!("{task}：{error}"));
                        continue;
                    }
                };
                // Explicit requests are owned by the control listener.
                if control.is_some() {
                    continue;
                }
            }
            match self.launch(&task, None, emit.clone(), true) {
                Ok(_) => resumed += 1,
                Err(error) => errors.push(format!("{task}：{error}")),
            }
        }
        if errors.is_empty() {
            Ok(resumed)
        } else {
            Err(errors.join("；"))
        }
    }

    pub fn shutdown(&self) -> Result<(), String> {
        self.0.closing.store(true, Ordering::Release);
        for control in self.0.input_reviews.lock().unwrap().values() {
            control.store(2, Ordering::Release);
        }
        self.0.installations.stop();
        self.0.codex_auth.stop();
        self.0.previews.lock().unwrap().clear();
        {
            let state = self.0.state.lock().unwrap();
            for (task, control) in &state.running {
                if let Some(directory) = &self.0.directory {
                    Self::request_control(directory, task, "stop")?;
                }
                control.store(2, Ordering::Release);
            }
        }
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !self.0.state.lock().unwrap().running.is_empty()
            || self.0.installations.active() > 0
            || self.0.codex_auth.active()
            || !self.0.input_reviews.lock().unwrap().is_empty()
        {
            if std::time::Instant::now() >= until {
                return Err("任务进程尚未完成退出，已保留停止请求与检查点".into());
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        Ok(())
    }

    pub fn open(
        directory: &Path,
        paths: &[PathBuf],
        configs: Vec<ModuleConfig>,
    ) -> Result<Self, String> {
        Self::build(paths, configs, Some(directory))
    }

    fn build(
        paths: &[PathBuf],
        configs: Vec<ModuleConfig>,
        directory: Option<&Path>,
    ) -> Result<Self, String> {
        let mut lock = None;
        let directory = directory
            .map(|dir| -> Result<PathBuf, String> {
                fs::create_dir_all(dir).map_err(message)?;
                let dir = dir.canonicalize().map_err(message)?;
                let file = OpenOptions::new()
                    .read(true)
                    .write(true)
                    .create(true)
                    .truncate(false)
                    .open(dir.join("native-session.lock"))
                    .map_err(message)?;
                // A concurrently spawned child may retain an inherited file
                // description briefly until exec closes it. Bound this grace
                // period; a live writer must still prevent a second session.
                let deadline = std::time::Instant::now() + std::time::Duration::from_millis(250);
                loop {
                    match file.try_lock() {
                        Ok(()) => break,
                        Err(std::fs::TryLockError::WouldBlock)
                            if std::time::Instant::now() < deadline =>
                        {
                            thread::sleep(std::time::Duration::from_millis(5));
                        }
                        Err(error) => {
                            return Err(format!(
                                "任务目录正由其他进程使用：{}（{error}）",
                                dir.display()
                            ))
                        }
                    }
                }
                lock = Some(file);
                Ok(dir)
            })
            .transpose()?;
        if let Some(directory) = &directory {
            retention::recover(directory)?;
            delete::recover(directory)?;
            crate::native_resources::register(directory)?;
        }
        let mut records = Vec::new();
        if let Some(dir) = &directory {
            let tasks = dir.join("native-tasks");
            fs::create_dir_all(&tasks).map_err(message)?;
            let mut files = fs::read_dir(tasks)
                .map_err(message)?
                .map(|item| item.map(|e| e.path()))
                .collect::<Result<Vec<_>, _>>()
                .map_err(message)?;
            files.sort();
            for path in files
                .into_iter()
                .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
            {
                let mut record: Record =
                    serde_json::from_reader(File::open(&path).map_err(message)?)
                        .map_err(|error| format!("{}: {error}", path.display()))?;
                if record.version != 1 {
                    return Err(format!("不支持的任务版本：{}", path.display()));
                }
                if path.file_stem().and_then(|s| s.to_str()) != Some(&record.task.id) {
                    return Err(format!("任务文件名与 ID 不一致：{}", path.display()));
                }
                if matches!(
                    record.task.status,
                    RunStatus::Running | RunStatus::Pausing | RunStatus::Stopping
                ) {
                    record.task.status = RunStatus::Interrupted;
                }
                for module in &mut record.task.modules {
                    if matches!(
                        module.status,
                        ModuleStatus::Running | ModuleStatus::Pausing | ModuleStatus::Stopping
                    ) {
                        module.status = ModuleStatus::Interrupted;
                        record.details.insert(
                            module.id.clone(),
                            "上次运行中断；请核对命令产生的结果后再运行".into(),
                        );
                    }
                }
                records.push(record);
            }
        }
        for path in paths {
            let task = load_task(path).map_err(|error| format!("{}: {error}", path.display()))?;
            records.push(Record {
                version: 1,
                task,
                commands: Vec::new(),
                details: BTreeMap::new(),
                attempts: BTreeMap::new(),
                agent: None,
                legacy: false,
                archive: None,
                retention: None,
                compatibility: None,
            });
        }
        let mut ids = HashSet::new();
        for record in &records {
            validate_id(&record.task.id)?;
            if !ids.insert(&record.task.id) {
                return Err(format!("duplicate task: {}", record.task.id));
            }
            let mut modules = HashSet::new();
            for module in &record.task.modules {
                validate_id(&module.id)?;
                if !modules.insert(&module.id) {
                    return Err(format!(
                        "duplicate module: {} / {}",
                        record.task.id, module.id
                    ));
                }
            }
            for command in &record.commands {
                validate_command(record, command)?;
            }
            let unique: HashSet<_> = record.commands.iter().map(|c| &c.module_id).collect();
            if unique.len() != record.commands.len() {
                return Err("duplicate module configuration".into());
            }
        }
        for config in configs {
            let record = records
                .iter_mut()
                .find(|r| r.task.id == config.task_id)
                .ok_or_else(|| format!("unknown task: {}", config.task_id))?;
            validate_command(record, &config)?;
            if record
                .commands
                .iter()
                .any(|c| c.module_id == config.module_id)
            {
                return Err(format!(
                    "duplicate module configuration: {} / {}",
                    config.task_id, config.module_id
                ));
            }
            record.commands.push(config);
        }
        if let Some(directory) = &directory {
            for record in &records {
                let path = directory
                    .join("native-control")
                    .join(format!("{}.json", record.task.id));
                let claimed = path.with_extension("resume");
                if claimed.is_file() {
                    match fs::hard_link(&claimed, &path) {
                        Ok(()) => {}
                        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                        Err(error) => return Err(message(error)),
                    }
                    fs::remove_file(claimed).map_err(message)?;
                }
            }
        }
        let restart_recovered = if let Some(directory) = &directory {
            restart::recover(directory, &mut records)?
        } else {
            false
        };
        let session = Self(Arc::new(Inner {
            state: Mutex::new(SessionState {
                records,
                running: BTreeMap::new(),
            }),
            directory,
            _lock: lock.map(Arc::new),
            closing: AtomicBool::new(false),
            previews: Mutex::new(BTreeMap::new()),
            installations: Arc::new(crate::agent_installation::Manager::default()),
            codex_auth: Arc::new(crate::codex_auth::Manager::default()),
            input_reviews: Mutex::new(BTreeMap::new()),
            chat_requests: Mutex::new(BTreeMap::new()),
        }));
        {
            let state = session.0.state.lock().unwrap();
            for record in &state.records {
                session.persist(record)?;
            }
        }
        if restart_recovered {
            restart::complete(session.0.directory.as_ref().unwrap())?;
        }
        Ok(session)
    }

    fn persist(&self, record: &Record) -> Result<(), String> {
        if let Some(dir) = &self.0.directory {
            save_json(
                &dir.join("native-tasks")
                    .join(format!("{}.json", record.task.id)),
                record,
            )
            .map_err(message)?;
        }
        Ok(())
    }

    pub fn tasks(&self) -> Vec<Task> {
        self.0
            .state
            .lock()
            .unwrap()
            .records
            .iter()
            .map(|r| r.task.clone())
            .collect()
    }

    pub fn list_tasks(&self) -> Vec<Value> {
        let state = self.0.state.lock().unwrap();
        state.records.iter().map(|record| {
            let modules: Vec<_> = record.task.modules.iter().map(|module| {
                let mut view = json!({ "id": module.id, "name": module.name, "status": module.status,
                    "runnable": record.commands.iter().any(|c| c.module_id == module.id) });
                if self.0.directory.is_some() { view["persistent"] = json!(true); }
                if let Some(detail) = record.details.get(&module.id) { view["detail"] = json!(detail); }
                if let Some(attempt) = record.attempts.get(&module.id) { view["attempt"] = json!(attempt); }
                view
            }).collect();
            {
                let mut view = json!({ "id": record.task.id, "name": record.task.name, "status": record.task.status, "modules": modules });
                if record.legacy{view["kind"]=json!("legacy");}
                if record.agent.is_some() {
                    view["kind"]=json!("agent");
                    if let Some(directory) = &self.0.directory {
                        match crate::agent_workflow::progress(&directory.join("native-runs").join(&record.task.id)) {
                            Ok(progress) => view["workflow"] = progress,
                            Err(error) => view["workflow_error"] = json!(error),
                        }
                    }
                }
                view
            }
        }).collect()
    }

    pub fn runnable(&self, task_id: &str, module_id: &str) -> bool {
        self.0
            .state
            .lock()
            .unwrap()
            .records
            .iter()
            .any(|r| r.task.id == task_id && r.commands.iter().any(|c| c.module_id == module_id))
    }

    pub fn create_task(&self, input: CreateTask) -> Result<Value, String> {
        self.create_task_with_legacy(input, None, None)
    }

    // AM-CONTRACT PE-05: 分配任务编号前读取应用侧的项目执行配置并验证完整请求。
    fn create_task_with_legacy(
        &self,
        mut input: CreateTask,
        mut legacy: Option<Value>,
        compatibility: Option<CompatibilityOrigin>,
    ) -> Result<Value, String> {
        if let Some(policy) = &input.retention {
            policy.validate()?;
        }
        if self.0.directory.is_none() {
            return Err("创建任务需要 --data-dir".into());
        }
        if input.name.trim().is_empty()
            || input.name.len() > 1000
            || (input.modules.is_empty() && input.agent.is_none())
            || (!input.modules.is_empty() && input.agent.is_some())
            || input.modules.len() > 100
        {
            return Err("任务名称不能为空，模块数量须为 1–100".into());
        }
        if input.attachments.len() > 20 {
            return Err("最多添加 20 个附件".into());
        }
        if let Some(preferences) = &input.supervision {
            preferences.validate()?;
        }
        for module in &input.modules {
            crate::agent_workflow::project_pipeline::guard_command(&module.cwd)?;
        }
        if !input.attachments.is_empty() {
            let agent = input.agent.as_mut().ok_or("附件需求须选择 AI 开发任务")?;
            for id in &input.attachments {
                agent.attachments.push(crate::attachments::resolve(
                    self.0.directory.as_ref().unwrap(),
                    id,
                )?);
            }
        }
        if let Some(old) = legacy.as_mut() {
            let agent = input
                .agent
                .as_mut()
                .ok_or("继续旧任务须配置原生角色与目标工作区")?;
            old["continuation"] =
                crate::legacy_import::prepare_task(old, self.0.directory.as_ref().unwrap(), agent)?;
        }
        if let Some(agent) = &mut input.agent {
            crate::agent_workflow::design::configure(agent);
            crate::agent_workflow::project_pipeline::configure(agent, self.0.directory.as_deref())?;
            agent.validate()?;
            agent.validate_service_limits(self.0.directory.as_ref().unwrap())?;
        }
        let mut state = self.0.state.lock().unwrap();
        if let Some((record, origin, saved)) = compatibility.as_ref().and_then(|origin| {
            state.records.iter().find_map(|record| {
                record.compatibility.as_ref()
                    .filter(|saved| saved.key == origin.key)
                    .map(|saved| (record, origin, saved))
            })
        }) {
            if saved.request == origin.request {
                return serde_json::to_value(&record.task).map_err(message);
            }
            return Err("此兼容运行目录已绑定，请恢复原任务或使用新的运行目录".into());
        }
        let sequence = self
            .0
            .directory
            .as_ref()
            .unwrap()
            .join("native-task-sequence.json");
        let mut serial = if sequence.exists() {
            let value: Value =
                serde_json::from_slice(&fs::read(&sequence).map_err(message)?).map_err(message)?;
            value["next"]
                .as_u64()
                .filter(|v| *v > 0)
                .ok_or("任务编号计数无效")?
        } else {
            1
        };
        while state
            .records
            .iter()
            .any(|r| r.task.id == format!("task-{serial}"))
            || self.0.directory.as_ref().is_some_and(|directory| {
                directory
                    .join("native-runs")
                    .join(format!("task-{serial}"))
                    .exists()
                    || directory
                        .join("native-archive")
                        .join(format!("task-{serial}.json"))
                        .exists()
                    || directory
                        .join("native-logs")
                        .join(format!("task-{serial}"))
                        .exists()
            })
        {
            serial += 1;
        }
        save_json(
            &sequence,
            &json!({"next":serial.checked_add(1).ok_or("任务编号已用尽")?}),
        )
        .map_err(message)?;
        let id = format!("task-{serial}");
        let mut record = Record {
            version: 1,
            task: Task {
                id: id.clone(),
                name: input.name.trim().into(),
                status: RunStatus::Pending,
                modules: Vec::new(),
            },
            commands: Vec::new(),
            details: BTreeMap::new(),
            attempts: BTreeMap::new(),
            agent: input.agent.clone(),
            legacy: false,
            archive: None,
            retention: input.retention.clone(),
            compatibility,
        };
        for (i, module) in input.modules.into_iter().enumerate() {
            if module.name.trim().is_empty() {
                return Err("模块名称不能为空".into());
            }
            let module_id = format!("module-{}", i + 1);
            record.task.modules.push(Module {
                id: module_id.clone(),
                name: module.name.trim().into(),
                status: ModuleStatus::Pending,
            });
            let config = ModuleConfig {
                task_id: id.clone(),
                module_id,
                program: module.program,
                args: module.args,
                cwd: module.cwd,
            };
            validate_command(&record, &config)?;
            if !config.cwd.is_dir() {
                return Err(format!("工作目录不存在：{}", config.cwd.display()));
            }
            record.commands.push(config);
        }
        if let Some(agent) = input.agent {
            let directory = self
                .0
                .directory
                .as_ref()
                .unwrap()
                .join("native-runs")
                .join(&id);
            crate::agent_workflow::initialize(&directory, &id, agent.clone())?;
            if let Some(legacy) = legacy {
                crate::agent_workflow::inherit_legacy(&directory, legacy)?;
            }
            let module_id = "agent".to_string();
            record.task.modules.push(Module {
                id: module_id.clone(),
                name: "需求开发与独立验收".into(),
                status: ModuleStatus::Pending,
            });
            record.commands.push(ModuleConfig {
                task_id: id.clone(),
                module_id,
                program: agent.worker.program,
                args: vec![],
                cwd: agent.cwd,
            });
        }
        self.persist(&record)?;
        let mut view = serde_json::to_value(&record.task).map_err(message)?;
        state.records.push(record);
        drop(state);
        if let Some(preferences) = input.supervision {
            let result=self.service_operation("supervision",json!({"task_id":id,"action":"save","cron":preferences.cron,"timezone":preferences.timezone,"provider":preferences.provider}));
            match result {
                Ok(result) => view["supervision"] = result,
                Err(error) => {
                    view["supervision_error"] =
                        json!(format!("任务已创建，巡检日程未配置成功：{error}"))
                }
            }
        }
        Ok(view)
    }

    /// Pause is cooperative at command boundaries. Stop terminates the direct child.
    pub fn control_task(&self, task_id: &str, action: &str) -> Result<(), String> {
        let mut state = self.0.state.lock().unwrap();
        if !state.running.contains_key(task_id) {
            let record = state
                .records
                .iter_mut()
                .find(|r| {
                    r.task.id == task_id
                        && r.agent.is_some()
                        && r.task.status != RunStatus::Succeeded
                })
                .ok_or("任务当前没有运行")?;
            let mut next = record.clone();
            let (status, module_status) = match action {
                "pause" => (RunStatus::Paused, ModuleStatus::Pending),
                "stop" => (RunStatus::Stopped, ModuleStatus::Stopped),
                _ => return Err("仅支持 pause 或 stop".into()),
            };
            next.task.status = status;
            for module in &mut next.task.modules {
                if module.status != ModuleStatus::Succeeded {
                    module.status = module_status.clone();
                }
            }
            self.persist(&next)?;
            if let Some(directory) = &self.0.directory {
                Self::request_control(directory, task_id, action)?;
            }
            *record = next;
            return Ok(());
        }
        let control = state
            .running
            .get(task_id)
            .cloned()
            .ok_or("任务当前没有运行")?;
        if control.load(Ordering::Acquire) == 2 {
            return Err("任务正在停止，请等待当前命令退出".into());
        }
        let current = state
            .records
            .iter_mut()
            .find(|r| r.task.id == task_id)
            .unwrap();
        let mut next = current.clone();
        let signal = match action {
            "pause" => {
                next.task.status = RunStatus::Pausing;
                1
            }
            "stop" => {
                next.task.status = RunStatus::Stopping;
                2
            }
            _ => return Err("仅支持 pause 或 stop".into()),
        };
        self.persist(&next)?;
        *current = next;
        if let Some(directory) = &self.0.directory {
            Self::request_control(directory, task_id, action)?;
        }
        control.store(signal, Ordering::Release);
        Ok(())
    }

    pub fn start_module(
        &self,
        task_id: &str,
        module_id: &str,
        emit: impl FnMut(ModuleUpdate) + Send + 'static,
    ) -> Result<thread::JoinHandle<()>, String> {
        self.launch(task_id, Some(module_id), emit, false)
    }

    /// Execute only unfinished modules in order. Explicit module starts may rerun completed commands.
    pub fn start_task(
        &self,
        task_id: &str,
        emit: impl FnMut(ModuleUpdate) + Send + 'static,
    ) -> Result<thread::JoinHandle<()>, String> {
        self.launch(task_id, None, emit, false)
    }

    fn launch(
        &self,
        task_id: &str,
        module_id: Option<&str>,
        mut emit: impl FnMut(ModuleUpdate) + Send + 'static,
        preserve_control: bool,
    ) -> Result<thread::JoinHandle<()>, String> {
        if self.is_shutting_down() {
            return Err("程序正在退出，已保留检查点".into());
        }
        let mut state = self.0.state.lock().unwrap();
        {
            let active = self.0.input_reviews.lock().unwrap();
            if (active.contains_key(task_id) || active.contains_key(&format!("chat:{task_id}")))
                && CHAT_OPERATION_TASK.with(|current| current.borrow().as_deref() != Some(task_id)) {
                return Err("AI 正在分析此任务，请等待分析结束后再运行任务".into());
            }
        }
        let record = state
            .records
            .iter()
            .find(|r| r.task.id == task_id)
            .ok_or_else(|| format!("unknown task: {task_id}"))?;
        let modules: Vec<_> = if let Some(id) = module_id {
            if !record.task.modules.iter().any(|m| m.id == id) {
                return Err(format!("unknown module: {task_id} / {id}"));
            }
            vec![id.to_owned()]
        } else {
            record
                .task
                .modules
                .iter()
                .filter(|m| m.status != ModuleStatus::Succeeded)
                .map(|m| m.id.clone())
                .collect()
        };
        if modules.is_empty() {
            return Err("任务没有待执行模块".into());
        }
        let commands: Vec<_> = modules
            .iter()
            .map(|id| {
                record
                    .commands
                    .iter()
                    .find(|c| c.module_id == *id)
                    .cloned()
                    .ok_or_else(|| format!("module has no registered command: {task_id} / {id}"))
            })
            .collect::<Result<_, _>>()?;
        if record.agent.is_none() {
            for command in &commands {
                crate::agent_workflow::project_pipeline::guard_command(&command.cwd)?;
            }
        }
        if state.running.contains_key(task_id) {
            return Err(format!(
                "module already running: {task_id} / {}",
                module_id.unwrap_or("*")
            ));
        }
        if preserve_control {
            if let Some(directory) = &self.0.directory {
                let path = directory
                    .join("native-control")
                    .join(format!("{task_id}.json"));
                if matches!(
                    crate::control::read_control(path).map_err(message)?,
                    Some(
                        crate::control::ControlAction::Pause | crate::control::ControlAction::Stop
                    )
                ) {
                    return Err("已保留用户的暂停或停止指令".into());
                }
            }
        }
        if let Some(directory) = self.0.directory.as_ref().filter(|_| !preserve_control) {
            let path = directory
                .join("native-control")
                .join(format!("{task_id}.json"));
            match fs::remove_file(path) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.to_string()),
            }
        }
        if record.agent.is_some() {
            let run = self
                .0
                .directory
                .as_ref()
                .ok_or("恢复任务需要持久化目录")?
                .join("native-runs")
                .join(task_id);
            let workflow = crate::agent_workflow::read(&run)?;
            let checkpoint =
                crate::run_checkpoint::open_run(&workflow.checkpoint_directory, &workflow.binding)
                    .map_err(message)?;
            if checkpoint.phase == crate::run_checkpoint::RunPhase::Waiting {
                crate::agent_workflow::manage(&run, "resume-wait", &json!({}))?;
            }
        }
        let control = Arc::new(AtomicU8::new(0));
        let id = task_id.to_owned();
        let session = self.clone();
        let worker_control = control.clone();
        // Reserve under the same mutex used by the worker. Persist before any process starts.
        let index = state.records.iter().position(|r| r.task.id == id).unwrap();
        let previous = state.records[index].clone();
        state.records[index].task.status = RunStatus::Running;
        if let Err(error) = self.persist(&state.records[index]) {
            state.records[index] = previous;
            return Err(error);
        }
        state.running.insert(id.clone(), control);
        let worker_id = id.clone();
        let handle = thread::Builder::new().spawn(move || loop {
            let mut result =
                session.execute_modules(&worker_id, commands.clone(), &worker_control, &mut emit);
            let mut state = session.0.state.lock().unwrap();
            let signal = session.control_signal(&worker_id, &worker_control);
            if result.is_ok() && signal == 0 {
                let record = state
                    .records
                    .iter()
                    .find(|r| r.task.id == worker_id)
                    .unwrap();
                if record.agent.is_some()
                    && record
                        .task
                        .modules
                        .iter()
                        .all(|m| m.status == ModuleStatus::Succeeded)
                {
                    let run = session
                        .0
                        .directory
                        .as_ref()
                        .unwrap()
                        .join("native-runs")
                        .join(&worker_id);
                    match crate::agent_workflow::pending_inputs(&run) {
                        Ok(value) if value.as_array().is_some_and(|rows| !rows.is_empty()) => {
                            drop(state);
                            continue;
                        }
                        Err(error) => result = Err(error),
                        _ => {}
                    }
                }
            }
            let record = state
                .records
                .iter_mut()
                .find(|r| r.task.id == worker_id)
                .unwrap();
            let mut failures = Vec::new();
            if let Err(error) = result {
                record.task.status = RunStatus::Failed;
                for module in &mut record.task.modules {
                    if module.status == ModuleStatus::Running {
                        module.status = ModuleStatus::Failed;
                        record.details.insert(module.id.clone(), error.clone());
                        failures.push(ModuleUpdate {
                            task_id: worker_id.clone(),
                            module_id: module.id.clone(),
                            event: ModuleEvent::Finished {
                                success: false,
                                detail: error.clone(),
                            },
                        });
                    }
                }
                eprintln!("任务 {} 保存或执行失败：{error}", worker_id);
            } else if record
                .task
                .modules
                .iter()
                .all(|m| m.status == ModuleStatus::Succeeded)
            {
                record.task.status = RunStatus::Succeeded;
            } else if worker_control.load(Ordering::Acquire) == 2 {
                record.task.status = RunStatus::Stopped;
            } else if worker_control.load(Ordering::Acquire) == 1 {
                record.task.status = RunStatus::Paused;
            } else if record
                .task
                .modules
                .iter()
                .any(|m| m.status == ModuleStatus::Failed)
            {
                record.task.status = RunStatus::Failed;
            } else {
                record.task.status = RunStatus::Pending;
            }
            let agent = record.agent.is_some();
            let failed = agent && record.task.status == RunStatus::Failed && signal == 0;
            let persisted = session.persist(record);
            if let Err(error) = &persisted {
                eprintln!("任务 {} 状态保存失败：{error}", worker_id);
            }
            state.running.remove(&worker_id);
            if let Some(directory) = &session.0.directory {
                if let Err(error) = retention::automatic(directory, &json!({"task_id":worker_id})) {
                    eprintln!("日志清理保留现场：{error}");
                }
            }
            drop(state);
            for event in failures {
                emit(event);
            }
            if agent {
                emit(ModuleUpdate { task_id: worker_id.clone(), module_id: String::new(), event: ModuleEvent::TaskStateChanged });
            }
            if failed && persisted.is_ok() {
                if let Err(error) = session.monitor_diagnosis(&worker_id, "auto") {
                    eprintln!("任务 {} 未启动失败诊断：{error}", worker_id);
                }
            }
            break;
        });
        handle.map_err(|error| {
            state.running.remove(&id);
            state.records[index] = previous;
            let _ = self.persist(&state.records[index]);
            format!("cannot start module thread: {error}")
        })
    }

    fn execute_modules(
        &self,
        task_id: &str,
        commands: Vec<ModuleConfig>,
        control: &AtomicU8,
        emit: &mut impl FnMut(ModuleUpdate),
    ) -> Result<(), String> {
        for config in commands {
            if self.control_signal(task_id, control) != 0 {
                break;
            }
            let module_id = &config.module_id;
            let attempt = {
                let mut state = self.0.state.lock().unwrap();
                let record = state
                    .records
                    .iter_mut()
                    .find(|r| r.task.id == task_id)
                    .unwrap();
                let mut next = record.clone();
                next.task
                    .modules
                    .iter_mut()
                    .find(|m| m.id == *module_id)
                    .unwrap()
                    .status = ModuleStatus::Running;
                let attempt = next.attempts.entry(module_id.clone()).or_default();
                *attempt += 1;
                let attempt = *attempt;
                next.details.remove(module_id);
                self.persist(&next)?;
                *record = next;
                attempt
            };
            let mut logs = if let Some(directory) = &self.0.directory {
                let cap = {
                    let state = self.0.state.lock().unwrap();
                    let record = state.records.iter().find(|r| r.task.id == task_id).unwrap();
                    retention::effective(directory, record)?.max_aggregate_log_mb
                };
                let dir = directory.join("native-logs").join(task_id).join(module_id);
                fs::create_dir_all(&dir).map_err(message)?;
                Some((
                    retention::LogFile::create(dir.join(format!("{attempt}.stdout")), cap)?,
                    retention::LogFile::create(dir.join(format!("{attempt}.stderr")), cap)?,
                ))
            } else {
                None
            };
            let event = |event| ModuleUpdate {
                task_id: task_id.into(),
                module_id: module_id.clone(),
                event,
            };
            emit(event(ModuleEvent::Started));
            let request = ExecutionRequest {
                program: config.program,
                args: config.args.into_iter().map(Into::into).collect(),
                cwd: config.cwd,
                environment: Vec::new(),
            };
            let agent = self
                .0
                .state
                .lock()
                .unwrap()
                .records
                .iter()
                .find(|r| r.task.id == task_id)
                .and_then(|r| r.agent.as_ref())
                .is_some();
            if agent {
                let directory = self
                    .0
                    .directory
                    .as_ref()
                    .unwrap()
                    .join("native-runs")
                    .join(task_id);
                let mut log_error = None;
                let outcome = crate::agent_workflow::run(&directory, control, |stream, bytes| {
                    if let Some((out, err)) = &mut logs {
                        let target = if stream == "stdout" { out } else { err };
                        if let Err(error) = target.write_all(bytes).and_then(|_| target.flush()) {
                            log_error = Some(error.to_string());
                        }
                    }
                    emit(event(ModuleEvent::Output {
                        stream: if stream == "stdout" {
                            "stdout"
                        } else {
                            "stderr"
                        },
                        bytes: bytes.to_vec(),
                    }));
                });
                if let Some((out, err)) = &mut logs {
                    if let Err(error) = out.sync_all().and_then(|_| err.sync_all()) {
                        log_error = Some(error.to_string());
                    }
                }
                let (success, detail, status) = match outcome {
                    Ok(crate::agent_workflow::WorkflowOutcome::Complete) => {
                        (true, "全部派单已独立验收".into(), ModuleStatus::Succeeded)
                    }
                    Ok(crate::agent_workflow::WorkflowOutcome::Paused) => (
                        false,
                        "已保存角色检查点并暂停".into(),
                        ModuleStatus::Pending,
                    ),
                    Ok(crate::agent_workflow::WorkflowOutcome::Stopped) => (
                        false,
                        "已停止，保留候选和累计预算".into(),
                        ModuleStatus::Stopped,
                    ),
                    Ok(crate::agent_workflow::WorkflowOutcome::Waiting(reason)) => {
                        (false, reason, ModuleStatus::Failed)
                    }
                    Err(error) => (false, error, ModuleStatus::Failed),
                };
                if let Some(error) = log_error {
                    return Err(error);
                }
                let mut state = self.0.state.lock().unwrap();
                let record = state
                    .records
                    .iter_mut()
                    .find(|r| r.task.id == task_id)
                    .unwrap();
                record
                    .task
                    .modules
                    .iter_mut()
                    .find(|m| m.id == *module_id)
                    .unwrap()
                    .status = status;
                record.agent = Some(crate::agent_workflow::read(&directory)?.config);
                record.details.insert(module_id.clone(), detail.clone());
                self.persist(record)?;
                drop(state);
                emit(event(ModuleEvent::Finished { success, detail }));
                break;
            }
            let stop = || self.control_signal(task_id, control) == 2;
            let mut log_error = None;
            let result = run_with_limits(
                &request,
                ExecutionTimeouts::default()
                    .with_stop_request(&stop)
                    .without_capture(),
                |output| {
                    let stream = match output.stream {
                        OutputStream::Stdout => "stdout",
                        OutputStream::Stderr => "stderr",
                    };
                    if let Some((out, err)) = &mut logs {
                        let target = if stream == "stdout" { out } else { err };
                        if let Err(error) =
                            target.write_all(&output.bytes).and_then(|_| target.flush())
                        {
                            log_error = Some(error.to_string());
                        }
                    }
                    emit(event(ModuleEvent::Output {
                        stream,
                        bytes: output.bytes,
                    }));
                },
            );
            if let Some((out, err)) = &mut logs {
                if let Err(error) = out.sync_all().and_then(|_| err.sync_all()) {
                    log_error = Some(error.to_string());
                }
            }
            let (success, detail, status) = match result {
                Ok(result) if result.interruption.is_some() => (
                    false,
                    "已停止；再次运行将重新执行此模块".into(),
                    ModuleStatus::Stopped,
                ),
                Ok(result) => (
                    result.status.success(),
                    result.status.to_string(),
                    if result.status.success() {
                        ModuleStatus::Succeeded
                    } else {
                        ModuleStatus::Failed
                    },
                ),
                Err(error) => (false, error.to_string(), ModuleStatus::Failed),
            };
            let (success, detail, status) = match log_error {
                Some(error) => (
                    false,
                    format!("日志保存失败：{error}；进程结果：{detail}"),
                    ModuleStatus::Failed,
                ),
                None => (success, detail, status),
            };
            {
                let mut state = self.0.state.lock().unwrap();
                let record = state
                    .records
                    .iter_mut()
                    .find(|r| r.task.id == task_id)
                    .unwrap();
                record
                    .task
                    .modules
                    .iter_mut()
                    .find(|m| m.id == *module_id)
                    .unwrap()
                    .status = status;
                record.details.insert(module_id.clone(), detail.clone());
                self.persist(record)?;
            }
            emit(event(ModuleEvent::Finished { success, detail }));
            if !success {
                break;
            }
        }
        Ok(())
    }

    fn control_signal(&self, task_id: &str, control: &AtomicU8) -> u8 {
        if let Some(directory) = &self.0.directory {
            let path = directory
                .join("native-control")
                .join(format!("{task_id}.json"));
            match crate::control::read_control(path) {
                Ok(Some(crate::control::ControlAction::Pause)) => {
                    control.store(1, Ordering::Release);
                }
                Ok(Some(crate::control::ControlAction::Stop)) | Err(_) => {
                    control.store(2, Ordering::Release);
                }
                _ => {}
            }
        }
        control.load(Ordering::Acquire)
    }

    /// Return a bounded tail; binary bytes remain unchanged and old attempts stay on disk.
    pub fn module_logs(&self, task_id: &str, module_id: &str) -> Result<Value, String> {
        let state = self.0.state.lock().unwrap();
        let record = state
            .records
            .iter()
            .find(|r| r.task.id == task_id)
            .ok_or_else(|| format!("unknown task: {task_id}"))?;
        if !record.task.modules.iter().any(|m| m.id == module_id) {
            return Err(format!("unknown module: {task_id} / {module_id}"));
        }
        let attempt = record.attempts.get(module_id).copied().unwrap_or(0);
        let mut view = json!({ "attempt": attempt, "persistent": self.0.directory.is_some(), "stdout": [], "stderr": [], "truncated": false });
        if let Some(dir) = &self.0.directory {
            for stream in ["stdout", "stderr"] {
                let path = dir
                    .join("native-logs")
                    .join(task_id)
                    .join(module_id)
                    .join(format!("{attempt}.{stream}"));
                let mut file = match File::open(path) {
                    Ok(file) => file,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(e) => return Err(message(e)),
                };
                let length = file.metadata().map_err(message)?.len();
                if length > 262_144 {
                    view["truncated"] = json!(true);
                }
                file.seek(SeekFrom::Start(length.saturating_sub(262_144)))
                    .map_err(message)?;
                let mut bytes = Vec::new();
                file.take(262_144)
                    .read_to_end(&mut bytes)
                    .map_err(message)?;
                view[stream] = json!(bytes);
            }
        }
        Ok(view)
    }
}

fn validate_id(id: &str) -> Result<(), String> {
    if id.is_empty()
        || id.len() > 200
        || id == "."
        || id == ".."
        || id.trim() != id
        || id.ends_with('.')
        || reserved_windows_name(id)
        || id.chars().any(|ch| {
            ch.is_control() || matches!(ch, '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*')
        })
    {
        return Err("任务和模块 ID 必须使用跨平台有效的文件名".into());
    }
    Ok(())
}
fn log_location(
    directory: &Path,
    record: &Record,
    module_id: &str,
    attempt: u64,
    stream: &str,
) -> Result<PathBuf, String> {
    validate_id(module_id)?;
    if !["stdout", "stderr"].contains(&stream)
        || attempt == 0
        || attempt > record.attempts.get(module_id).copied().unwrap_or(0)
    {
        return Err("日志尝试编号或输出流无效".into());
    }
    if !record
        .task
        .modules
        .iter()
        .any(|module| module.id == module_id)
    {
        return Err("模块不存在".into());
    }
    let path = directory
        .join("native-logs")
        .join(&record.task.id)
        .join(module_id)
        .join(format!("{attempt}.{stream}"));
    if !path.exists() {
        if let Some(receipt) = retention::receipt(directory, &path)? {
            return Err(format!(
                "日志已按保留策略清理（时间：{}），检查点和交付证据保留",
                receipt["at"]
            ));
        }
    }
    if path.ancestors().any(Path::is_symlink) || !path.is_file() {
        return Err("日志文件不存在或通过符号链接访问".into());
    }
    Ok(path)
}

fn reserved_windows_name(id: &str) -> bool {
    let name = id
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    matches!(name.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ["COM", "LPT"].iter().any(|prefix| {
            name.strip_prefix(prefix).is_some_and(|suffix| {
                matches!(suffix, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9")
            })
        })
}

fn validate_command(record: &Record, config: &ModuleConfig) -> Result<(), String> {
    if config.task_id != record.task.id
        || !record.task.modules.iter().any(|m| m.id == config.module_id)
    {
        return Err(format!(
            "unknown module: {} / {}",
            config.task_id, config.module_id
        ));
    }
    // The agent module is a logical entry into the saved role workflow. MCP
    // roles have no CLI program; this placeholder is never spawned directly.
    let agent_module = record.agent.is_some() && config.module_id == "agent";
    if (!agent_module && !config.program.is_absolute()) || !config.cwd.is_absolute() {
        return Err("module program and working directory must be absolute".into());
    }
    Ok(())
}

fn message(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[cfg(all(test, target_os = "linux"))]
mod chat_queue_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn queue_preserves_activation_and_cancel_persistence_errors() {
        for cancel in [false, true] {
            let root = std::env::temp_dir().join(format!("am-queue-error-{}-{cancel}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            let session = Session::open(&root.join("data"), &[], vec![]).unwrap();
            let run = root.join("run");
            let message = run.join("monitor-diagnoses/revision/chat/message");
            fs::create_dir_all(&message).unwrap();
            save_json(&message.join("request.json"), &json!({"id":"message","sequence":1,"diagnosis":{}})).unwrap();
            save_json(&message.join("status.json"), &json!({"status":"queued"})).unwrap();
            session.0.chat_requests.lock().unwrap().insert("task".into(), Arc::new(Mutex::new(())));
            session.0.input_reviews.lock().unwrap().insert("chat:task".into(), Arc::new(AtomicU8::new(0)));
            if cancel { fs::set_permissions(&message, fs::Permissions::from_mode(0o555)).unwrap(); }
            session.run_chat_queue("task", &run, &AtomicU8::new(if cancel { 2 } else { 0 }));
            fs::set_permissions(&message, fs::Permissions::from_mode(0o755)).unwrap();
            let error: Value = serde_json::from_slice(&fs::read(run.join("chat-queue-error.json")).unwrap()).unwrap();
            assert!(error["error"].as_str().unwrap().contains(if cancel { "取消状态" } else { "出队失败" }), "{error}");
            assert!(!session.0.input_reviews.lock().unwrap().contains_key("chat:task"));
            let status: Value = serde_json::from_slice(&fs::read(message.join("status.json")).unwrap()).unwrap();
            assert_eq!(status["status"], if cancel { "queued" } else { "failed" });
            assert!(message.join("request.json").is_file());
            drop(session);
            fs::remove_dir_all(root).unwrap();
        }
    }
}
