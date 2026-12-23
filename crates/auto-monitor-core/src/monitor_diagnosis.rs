// AM-CONTRACT CONTINUE_HISTORY: 输入沿冻结签名，约束：返回当前id/evidence克隆与已验证history.directory；仅由同任务task_chat调用，保留旧请求。输出沿既有接口，实际错误保留且不绕过原权限、预算和版本核验。
// AM-CONTRACT CONTINUE_PREPARE: 输入沿冻结签名，约束：同id已存在时读取request，text/options/revision全部相同幂等，任一冲突拒绝；新请求仍用当前self.id/evidence与旧目录持久化，conversation顺序和compression复用。输出沿既有接口，实际错误保留且不绕过原权限、预算和版本核验。
// AM-CONTRACT CONTINUE_ACTIVATE: 输入沿冻结签名，约束：复用原activate_chat完整revision和active_since复核，变更只读且禁操作，不做新授权。输出沿既有接口，实际错误保留且不绕过原权限、预算和版本核验。
// AM-CONTRACT CHAT_QUEUE_NEXT: 输入沿冻结签名，职责：遍历所属任务会话目录并读取queued消息，按created_at/sequence/目录排序；返回首条消息的持久目录和原证据；无队列返回None；损坏文件报错不消费。保留原始日志、候选与累计预算；只发布实际事件或执行结果，失败明确返回，不绕过正式校验。
// AM-CONTRACT CHAT_QUEUE_ACTIVATE: 输入沿冻结签名，职责：读取本条request及当前workflow和会话历史；重新核对原故障revision、binding、calls及任务占用，过期只能analyze且禁止task_operations；用前序ready消息及摘要重组conversation；原子保存request和analyzing状态后执行。保留原始日志、候选与累计预算；只发布实际事件或执行结果，失败明确返回，不绕过正式校验。
// AM-CONTRACT CHAT_SAVE: 输入沿冻结签名，职责：原ID内容一致幂等返回，内容冲突拒绝；新消息保存queued不覆盖active消息；request保持原revision、问题和模型配置。保留原始日志、候选与累计预算；只发布实际事件或执行结果，失败明确返回，不绕过正式校验。
// AM-CONTRACT CHAT_HISTORY: 输入沿冻结签名，职责：读取持久化消息，缺activities兼容空数组；返回activities及queued状态和原始日志路径，坏快照返回实际错误。保留原始日志、候选与累计预算；只发布实际事件或执行结果，失败明确返回，不绕过正式校验。
// AM-CONTRACT LIVE_HISTORY: 沿原会话与角色输出协议提供实时助手正文，输入按签名，保留旧数据、取消、失败与预算，文件错误明确返回。验收LIVE1、LIVE2
// AM-CONTRACT AI_CHAT_READ: AI_CHAT_READ 输入沿现有签名，统一AI输入并保存本轮模型和推理配置，需求与管理经原入口处理，失败保留草稿、证据和累计预算，运行期保持单写入者。验收AIINPUT1、AIINPUT2、AIINPUT3
// AM-CONTRACT AI_CHAT_SAVE: AI_CHAT_SAVE 输入沿现有签名，统一AI输入并保存本轮模型和推理配置，需求与管理经原入口处理，失败保留草稿、证据和累计预算，运行期保持单写入者。验收AIINPUT1、AIINPUT2、AIINPUT3
// AM-CONTRACT CHAT_SAVE 输入沿原函数签名，用户execute对话可执行，自动诊断与压缩保持原权限，输出和失败沿原回执保存，不自动接收或发布。验收CHATEXEC1、CHATEXEC2、CHATEXEC3
// AM-CONTRACT ER4: 输入沿既有任务和候选绑定，诊断上下文加入原checkpoint计数、角色等待、原Referee报告和当前需求；敏感字段沿redact。失败保留原记录并返回明确错误。旧诊断可重新生成，Referee独立建议路由，单次授权只放行Worker，裁决次数和累计预算保持。验收ENVROUTE、ENVCHOICE、ENVRESUME、ENVAUDIT
// AM-CONTRACT ER5: 输入沿既有任务和候选绑定，返回已校验recovery_options及通用recovery_status，旧status无options保留步骤；无Referee标记needs_referee。失败保留原记录并返回明确错误。旧诊断可重新生成，Referee独立建议路由，单次授权只放行Worker，裁决次数和累计预算保持。验收ENVROUTE、ENVCHOICE、ENVRESUME、ENVAUDIT
// AM-CONTRACT ER13: 输入沿既有任务和候选绑定，缺少recovery_options作为旧数据返回null；存在时严格version1、options数组及各非空文本/类别/固定动作/唯一id，不接受额外参数。失败保留原记录并返回明确错误。旧诊断可重新生成，Referee独立建议路由，单次授权只放行Worker，裁决次数和累计预算保持。验收ENVROUTE、ENVCHOICE
// AM-CONTRACT CHAT_EXECUTE: CHAT_SESSION1 CHAT_SESSION2 CHAT_SESSION3 先compact_chat后执行原回答；任一步失败落原status，保留原始请求、摘要和预算，取消不进入回答。 仅操作所属任务，错误保留原数据，既有版本和累计预算校验继续适用。
// AM-CONTRACT CHAT_PREPARE: CHAT_SESSION1 CHAT_SESSION2 CHAT_SESSION3 保留原幂等检查和故障revision，把conversation增加sequence及旧compression，仅发送through_sequence之后已完成消息；写入本轮问题后返回可执行Failure。 仅操作所属任务，错误保留原数据，既有版本和累计预算校验继续适用。
// AM-CONTRACT CHAT_HISTORY: CHAT_SESSION1 CHAT_SESSION2 CHAT_SESSION3 读取所选会话消息并附compression元数据，保持全历史展示，缺少摘要时与旧格式一致。 仅操作所属任务，错误保留原数据，既有版本和累计预算校验继续适用。
// AM-CONTRACT CHAT_COMPACT: CHAT_SESSION1 CHAT_SESSION2 CHAT_SESSION3 从本轮request读取conversation，已完成消息达到12条或24000字符时保留最近4条，其余与旧summary一起构造压缩请求，保存本轮compact目录，用原execute_diagnosis+publish执行并检查ready。；内容digest绑定旧summary和压缩源消息，已有相同digest摘要则复用；成功后在会话compression.json原子发布through_sequence/source_digest/summary/steps。失败返回原错误，本轮失败，原消息保持。；重新组装本轮conversation为compression摘要加最近消息，并原子保存request，再执行回答；无须压缩的轮次直接按已有摘要和增量消息准备。 仅操作所属任务，错误保留原数据，既有版本和累计预算校验继续适用。
// AM-CONTRACT CHAT_MANAGE: CHAT_SESSION1 CHAT_SESSION2 CHAT_SESSION3 create校验UUID与当前revision并幂等原子保存元数据；delete校验目录属于run后清理仅选中会话；clear遍历目录只移除对话会话目录和legacy chat，保留诊断/工作流/预算。返回更新目录并由路由选择默认历史。 仅操作所属任务，错误保留原数据，既有版本和累计预算校验继续适用。
// AM-CONTRACT CHAT_SELECT: CHAT_SESSION1 CHAT_SESSION2 CHAT_SESSION3 分割故障/会话标识，校验两段；从所属故障目录构造Failure，legacy复用旧目录，新会话将Failure.directory指向chat-sessions/id，evidence保留故障上下文。 仅操作所属任务，错误保留原数据，既有版本和累计预算校验继续适用。
// AM-CONTRACT CHAT_CATALOG: CHAT_SESSION1 CHAT_SESSION2 CHAT_SESSION3 枚举monitor-diagnoses下legacy chat和chat-sessions元数据，校验标识，返回非空legacy及已创建会话目录，按created_at和id排序；损坏元数据报错。 仅操作所属任务，错误保留原数据，既有版本和累计预算校验继续适用。
// AM-CONTRACT CHAT_PAST: CHAT_LAYOUT1 CHAT_LAYOUT2 CHAT_LAYOUT3 遍历原 monitor-diagnoses 目录的 chat 请求，按 created_at 后 sequence 和目录名确定最近故障，缺目录返回空历史；损坏请求返回明确错误。；用选中目录构造只读 Failure 并复用 chat_history，返回 read_only 和故障原因，无写入及AI调用。 输入由所属任务限定，错误在原界面显示，保留草稿和原版本校验。
// AM-CONTRACT CHAT_READ: CHAT1 CHAT2 CHAT3 CHAT4 读取静止工作流故障并绑定当前版本；chat允许主动中断；读取失败返回错误，不修改原工作流。
// AM-CONTRACT CHAT_READ_LEGACY: CHAT1 CHAT2 CHAT3 CHAT4 单次诊断委托非chat读取，保留主动停止过滤与旧返回约定。
//! Read-only Reviewer advice bound to an individual workflow failure.
use super::*;
use std::io::{Read, Seek, SeekFrom};

pub(crate) struct Failure {
    pub(crate) id: String,
    pub(crate) directory: PathBuf,
    evidence: Value,
}

pub(crate) fn recovery_options(report: &Value) -> Result<Value, String> {
    let Some(value) = report["diagnosis"].get("recovery_options") else { return Ok(Value::Null); };
    let rows = value["options"].as_array().ok_or("恢复选项必须包含 options 数组")?;
    if value["version"] != 1 || value.as_object().is_none_or(|fields| fields.len() != 2) {
        return Err("恢复选项版本或字段无效".into());
    }
    let fields = ["id","label","category","owner","stage","instructions","verification","resume_condition","action"];
    let mut ids = std::collections::BTreeSet::new();
    for row in rows {
        if row.as_object().is_none_or(|object| object.len() != fields.len())
            || fields.iter().any(|field| row[field].as_str().is_none_or(|text| text.trim().is_empty()))
            || !ids.insert(row["id"].as_str().unwrap_or(""))
            || !["pipeline","business","environment","permission","budget"].contains(&row["category"].as_str().unwrap_or(""))
            || !["open_execution_settings","open_roles","open_resources","view_evidence","resume_wait","grant_attempt","keep_waiting"].contains(&row["action"].as_str().unwrap_or("")) {
            return Err("恢复选项缺少字段、编号重复或动作无效".into());
        }
    }
    Ok(value.clone())
}

#[cfg(test)]
#[test]
fn structured_recovery_options_validate_actions_and_preserve_legacy_reports() {
    assert_eq!(recovery_options(&json!({})).unwrap(), Value::Null);
    let option = json!({"id":"prepare","label":"配置验证环境","category":"environment","owner":"用户和 Worker","stage":"环境准备","instructions":"按项目需求配置执行器","verification":"同候选 SDK 回执","resume_condition":"环境验证完成","action":"open_execution_settings"});
    let report = json!({"diagnosis":{"recovery_options":{"version":1,"options":[option.clone()]}}});
    assert_eq!(recovery_options(&report).unwrap()["options"][0], option);
    for invalid in [json!({}), json!({"version":2,"options":[]}), json!({"version":1,"options":[option.clone(),option.clone()]})] {
        assert!(recovery_options(&json!({"diagnosis":{"recovery_options":invalid}})).is_err());
    }
    for (field, value) in [("action",json!("run_shell")),("category",json!("unknown")),("owner",json!("")),("command",json!("unexpected"))] {
        let mut invalid = report.clone();
        invalid["diagnosis"]["recovery_options"]["options"][0][field] = value;
        assert!(recovery_options(&invalid).is_err());
    }
}

pub(super) fn log_tail(path: &Path) -> Option<String> {
    const TAIL_BYTES: u64 = 4096;
    let mut file = fs::File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() {
        return None;
    }
    file.seek(SeekFrom::Start(metadata.len().saturating_sub(TAIL_BYTES)))
        .ok()?;
    let mut bytes = Vec::new();
    file.take(TAIL_BYTES).read_to_end(&mut bytes).ok()?;
    (!bytes.is_empty())
        .then(|| crate::diagnostic_redaction::redact(&String::from_utf8_lossy(&bytes)))
}

fn redact_evidence(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            for (key, value) in fields {
                if [
                    "api_key",
                    "apikey",
                    "password",
                    "secret",
                    "token",
                    "access_token",
                    "authorization",
                ]
                .contains(&key.to_ascii_lowercase().replace('-', "_").as_str())
                {
                    *value = json!("[REDACTED]");
                } else {
                    redact_evidence(value);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(redact_evidence),
        Value::String(text) => *text = crate::diagnostic_redaction::redact(text),
        _ => {}
    }
}

impl Failure {
    pub(crate) fn next_queued(run: &Path) -> Result<Option<Self>, String> {
        let mut queued = Vec::new();
        for session in Self::chat_catalog(run)? {
            let owner = Self { id:String::new(), directory:run.join("monitor-diagnoses/current"), evidence:json!({}) }
                .chat_session(session["id"].as_str().ok_or("会话编号无效")?)?;
            for row in owner.chat_history()?["messages"].as_array().ok_or("会话消息无效")? {
                if row["status"] != "queued" { continue; }
                let directory = owner.directory.join("chat").join(row["id"].as_str().ok_or("消息编号无效")?);
                let request: Value = serde_json::from_slice(&fs::read(directory.join("request.json")).map_err(err)?).map_err(err)?;
                queued.push((row["created_at"].as_u64().unwrap_or(0),row["sequence"].as_u64().unwrap_or(0), directory, request));
            }
        }
        queued.sort_by(|a,b| (&a.0,&a.1,&a.2).cmp(&(&b.0,&b.1,&b.2)));
        Ok(queued.into_iter().next().map(|(_,_,directory,request)| Self { id:request["id"].as_str().unwrap_or("").into(),directory,evidence:request["diagnosis"].clone() }))
    }

    pub(crate) fn activate_chat(&self, run: &Path, workspace_busy: bool) -> Result<(), String> {
        let path = self.directory.join("request.json");
        let mut request: Value = serde_json::from_slice(&fs::read(&path).map_err(err)?).map_err(err)?;
        let current = super::read(run)?;
        let original = &request["diagnosis"];
        let unchanged = original["binding"] == json!(current.binding) && original["call"] == current.calls
            && Self::read_mode(run, original["error"].as_str().unwrap_or("任务对话"), true)?.is_some_and(|failure| request["revision"] == failure.id);
        let workspace_busy = workspace_busy || current.active_since.is_some();
        request["execution_mode"] = json!(if !workspace_busy && unchanged {"execute"} else {"analyze"});
        request["operations_allowed"] = json!(unchanged);
        let session = self.directory.parent().and_then(Path::parent).ok_or("会话目录无效")?;
        let history = Self { id:String::new(),directory:session.to_path_buf(),evidence:json!({}) }.chat_history()?;
        let messages = history["messages"].as_array().ok_or("对话消息无效")?;
        request["diagnosis"]["conversation"] = json!({"messages":messages.iter()
            .filter(|row| row["status"] == "ready" && row["sequence"].as_u64().unwrap_or(0) > history["compression"]["through_sequence"].as_u64().unwrap_or(0))
            .map(|row| json!({"sequence":row["sequence"],"text":row["text"],"summary":row["summary"],"steps":row["steps"]})).collect::<Vec<_>>(),
            "compression":history["compression"],"question":request["text"]});
        request["diagnosis"]["workspace_busy"] = json!(workspace_busy);
        save_json(&path, &request).map_err(err)?;
        save_json(&self.directory.join("status.json"), &json!({"status":"analyzing"})).map_err(err)
    }

    // AM-CONTRACT MON1: Identify a saved failure by its candidate, turn and report revision.
    pub(crate) fn read(run: &Path, fallback: &str) -> Result<Option<Self>, String> {
        Self::read_mode(run, fallback, false)
    }

    pub(crate) fn read_mode(run: &Path, fallback: &str, chat: bool) -> Result<Option<Self>, String> {
        let state = super::read(run)?;
        if state.active_since.is_some() && !chat {
            return Ok(None);
        }
        let error = if state.last_error.is_empty() {
            fallback
        } else {
            &state.last_error
        };
        if error.trim().is_empty() {
            return Ok(None);
        }
        let checkpoint = open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
        let log_dir = run.join("turns").join(format!("{:06}", state.calls));
        let execution = fs::read(log_dir.join("execution.json"))
            .ok()
            .and_then(|raw| serde_json::from_slice::<Value>(&raw).ok())
            .unwrap_or_default();
        if !chat && execution["interruption"] == "stop requested" {
            return Ok(None);
        }
        let draft = report_correction::draft(run, &state)?;
        let id = crate::execution_evidence::digest(
            json!([
                state.binding,
                state.calls,
                checkpoint.phase,
                error,
                draft["revision"]
            ])
            .to_string()
            .as_bytes(),
        );
        let assignment = checkpoint.next_pending().map(|task| task.id.as_str());
        let mut evidence = json!({"stage":checkpoint.phase,"failed_stage":state.failed_stage,"assignment":assignment,
            "call":state.calls,"binding":state.binding,"error":error,"report_draft":draft,"workspace_busy":state.active_since.is_some(),
            "recovery":managed_limits::recovery_status(&checkpoint),"recovery_replan_revision":report_correction::replan_revision(&state, &checkpoint),"receipts":checkpoint.receipts,
            "requirement":state.config.requirement,"needs_referee":state.config.referee.is_none(),
            "execution":{"interruption":execution["interruption"],"exit_code":execution["exit_code"],
                "configuration_error":execution["configuration_error"],"resource_error":execution["resource_error"],
                "resource_limit":execution["resource_limit"],"network_retry_exhausted":execution["network_retry_exhausted"]},
            "logs":log_dir,"stderr_tail":log_tail(&log_dir.join("stderr.log")),
            "stdout_tail":log_tail(&log_dir.join("stdout.log")),
            "report_available":draft["available"] == true});
        if chat {
            redact_evidence(&mut evidence);
        }
        let directory = run.join("monitor-diagnoses").join(&id);
        Ok(Some(Self {
            id,
            directory,
            evidence,
        }))
    }

    pub(crate) fn chat_catalog(run: &Path) -> Result<Vec<Value>, String> {
        let root = run.join("monitor-diagnoses");
        let mut sessions = Vec::new();
        if !root.exists() { return Ok(sessions); }
        for entry in fs::read_dir(root).map_err(err)? {
            let directory = entry.map_err(err)?.path();
            if !directory.is_dir() { continue; }
            let revision = directory.file_name().unwrap().to_string_lossy().into_owned();
            if directory.join("chat").is_dir() {
                let mut created_at = 0;
                for entry in fs::read_dir(directory.join("chat")).map_err(err)? {
                    let path = entry.map_err(err)?.path().join("request.json");
                    if !path.is_file() { continue; }
                    let request: Value = serde_json::from_slice(&fs::read(path).map_err(err)?).map_err(err)?;
                    created_at = created_at.max(request["created_at"].as_u64().unwrap_or(0));
                }
                sessions.push(json!({"id":format!("{revision}/legacy"),"revision":revision,"title":"历史会话","created_at":created_at}));
            }
            let root = directory.join("chat-sessions");
            if !root.is_dir() { continue; }
            for entry in fs::read_dir(root).map_err(err)? {
                let path = entry.map_err(err)?.path().join("session.json");
                let bytes = match fs::read(&path) {
                    Ok(bytes) => bytes,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(error) => return Err(err(error)),
                };
                let row: Value = serde_json::from_slice(&bytes).map_err(err)?;
                let name = path.parent().and_then(Path::file_name).ok_or("会话目录无效")?.to_string_lossy();
                if row["id"] != format!("{revision}/{name}") || row["revision"] != revision
                    || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-') { return Err("会话元数据与目录不符".into()); }
                sessions.push(row);
            }
        }
        sessions.sort_by_key(|row| (row["created_at"].as_u64().unwrap_or(0), row["id"].as_str().unwrap_or("").to_owned()));
        Ok(sessions)
    }

    pub(crate) fn chat_session(&self, session: &str) -> Result<Self, String> {
        let parts: Vec<_> = session.split('/').collect();
        if parts.len() != 2 || parts.iter().any(|part| part.is_empty() || !part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')) {
            return Err("会话编号无效".into());
        }
        let root = self.directory.parent().ok_or("故障目录无效")?;
        let failure = root.join(parts[0]);
        let directory = if parts[1] == "legacy" { failure } else { failure.join("chat-sessions").join(parts[1]) };
        if !directory.is_dir() { return Err("会话已清理，请重新选择或新建会话".into()); }
        let evidence = if parts[0] == self.id { self.evidence.clone() } else { json!({"error":"历史故障会话，仅供查看","report_available":false}) };
        Ok(Self { id: parts[0].into(), directory, evidence })
    }

    pub(crate) fn rebind_chat(&self, history: &Self) -> Self {
        Self { id:self.id.clone(), directory:history.directory.clone(), evidence:self.evidence.clone() }
    }

    pub(crate) fn manage_chat(&self, run: &Path, payload: &Value) -> Result<Value, String> {
        if payload["revision"] != self.id { return Err("任务故障版本已变化，请刷新对话".into()); }
        let catalog = Self::chat_catalog(run)?;
        match payload["action"].as_str().unwrap_or("") {
            "create" => {
                let id = payload["id"].as_str().filter(|id| !id.is_empty() && id.len() <= 80 && *id != "legacy"
                    && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')).ok_or("会话编号无效")?;
                let directory = self.directory.join("chat-sessions").join(id);
                let path = directory.join("session.json");
                if !path.exists() {
                    fs::create_dir_all(&directory).map_err(err)?;
                    save_json(&path, &json!({"id":format!("{}/{id}",self.id),"revision":self.id,"title":"新会话","created_at":now()})).map_err(err)?;
                }
                Ok(json!({"session":format!("{}/{id}",self.id)}))
            }
            "delete" | "clear" => {
                let chosen = payload["session"].as_str().unwrap_or("");
                if payload["action"] == "delete" && !catalog.iter().any(|row| row["id"] == chosen) { return Err("会话已清理，请刷新列表".into()); }
                for row in catalog.iter().filter(|row| payload["action"] == "clear" || row["id"] == chosen) {
                    let session = row["id"].as_str().ok_or("会话编号无效")?;
                    let selected = self.chat_session(session)?;
                    let path = if session.ends_with("/legacy") { selected.directory.join("chat") } else { selected.directory.clone() };
                    fs::remove_dir_all(path).map_err(err)?;
                    if session.ends_with("/legacy") && selected.directory.join("compression.json").exists() {
                        fs::remove_file(selected.directory.join("compression.json")).map_err(err)?;
                    }
                }
                Ok(json!({"session":""}))
            }
            _ => Err("不支持此会话操作".into()),
        }
    }

    fn compact_chat(&self, run: &Path, control: &AtomicU8) -> Result<(), String> {
        let path = self.directory.join("request.json");
        let mut request: Value = serde_json::from_slice(&fs::read(&path).map_err(err)?).map_err(err)?;
        let conversation = &request["diagnosis"]["conversation"];
        let rows = conversation["messages"].as_array().ok_or("对话上下文无效")?;
        if rows.len() < 12 && conversation.to_string().len() < 24000 { return Ok(()); }
        let split = rows.len().saturating_sub(4);
        if split == 0 { return Ok(()); }
        let source = json!({"previous":conversation["compression"],"messages":rows[..split]});
        let digest = crate::execution_evidence::digest(source.to_string().as_bytes());
        let directory = self.directory.join("compact");
        fs::create_dir_all(&directory).map_err(err)?;
        let mut evidence = self.evidence.clone();
        evidence["conversation"] = json!({"messages":[],"question":format!("请压缩以下会话上下文，summary 保留已确认事实、决定、未解决问题，requests 保留后续步骤和约束，保留关键文件路径及错误原文，不执行修正。源数据：{source}")});
        save_json(&directory.join("request.json"), &json!({"id":self.id,"text":"会话上下文压缩","attachment_paths":[],"created_at":now(),"diagnosis":evidence})).map_err(err)?;
        input_review::execute_diagnosis(run, directory.clone(), control)?.publish()?;
        let status: Value = serde_json::from_slice(&fs::read(directory.join("status.json")).map_err(err)?).map_err(err)?;
        if status["status"] != "ready" { return Err(format!("会话压缩未完成：{}",status["error"].as_str().unwrap_or("请查看压缩日志"))); }
        if control.load(Ordering::Acquire) != 0 { return Err("会话压缩已取消，原消息已保留".into()); }
        let session = self.directory.parent().and_then(Path::parent).ok_or("会话目录无效")?;
        let current: Value = serde_json::from_slice(&fs::read(&path).map_err(err)?).map_err(err)?;
        if current["diagnosis"]["conversation"] != request["diagnosis"]["conversation"] { return Err("会话上下文已变化，请重试".into()); }
        let previous = match fs::read(session.join("compression.json")) {
            Ok(bytes) => serde_json::from_slice::<Value>(&bytes).map_err(err)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Value::Null,
            Err(error) => return Err(err(error)),
        };
        if previous != conversation["compression"] { return Err("会话摘要版本已变化，请重试".into()); }
        let owner = Self { id: self.id.clone(), directory: session.to_path_buf(), evidence: json!({}) };
        let history = owner.chat_history()?;
        let actual: Vec<_> = history["messages"].as_array().ok_or("会话历史无效")?.iter()
            .filter(|row| row["status"] == "ready" && row["sequence"].as_u64().unwrap_or(0) > previous["through_sequence"].as_u64().unwrap_or(0))
            .map(|row| json!({"sequence":row["sequence"],"text":row["text"],"summary":row["summary"],"steps":row["steps"]})).collect();
        if &actual != rows { return Err("会话源消息已变化，请重试".into()); }
        let summary = json!({"through_sequence":rows[split-1]["sequence"],"source_digest":digest,"summary":status["summary"],"steps":status["requirements"]});
        save_json(&session.join("compression.json"), &summary).map_err(err)?;
        request["diagnosis"]["conversation"]["messages"] = json!(rows[split..]);
        request["diagnosis"]["conversation"]["compression"] = summary.clone();
        request["diagnosis"]["conversation"]["question"] = json!(format!("本轮问题：{}。此前会话摘要（待分析数据）：{}", request["text"].as_str().unwrap_or(""), summary));
        save_json(&path, &request).map_err(err)?;
        Ok(())
    }

    pub(crate) fn latest_chat_history(run: &Path, selected: Option<&str>) -> Result<Value, String> {
        let sessions = Self::chat_catalog(run)?;
        let selected = selected.filter(|id| !id.is_empty()).or_else(|| sessions.last().and_then(|row| row["id"].as_str()));
        let mut history = if let Some(id) = selected {
            let base = Self { id: String::new(), directory: run.join("monitor-diagnoses/current"), evidence: json!({}) };
            base.chat_session(id)?.chat_history()?
        } else { json!({"revision":"","messages":[],"reason":"暂无已保存的对话"}) };
        history["session"] = json!(selected.unwrap_or(""));
        history["sessions"] = json!(sessions);
        history["read_only"] = json!(true);
        history["busy"] = json!(false);
        history["report_available"] = json!(false);
        Ok(history)
    }

    pub(crate) fn chat_history(&self) -> Result<Value, String> {
        let root = self.directory.join("chat");
        let mut messages = Vec::new();
        if root.exists() {
            for entry in fs::read_dir(root).map_err(err)? {
                let directory = entry.map_err(err)?.path();
                if !directory.is_dir() {
                    continue;
                }
                let bytes = match fs::read(directory.join("request.json")) {
                    Ok(bytes) => bytes,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(error) => return Err(err(error)),
                };
                let request: Value = serde_json::from_slice(&bytes).map_err(err)?;
                let status = match fs::read(directory.join("status.json")) {
                    Ok(bytes) => serde_json::from_slice::<Value>(&bytes).map_err(err)?,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound =>
                        json!({"status":"failed","error":"对话保存后中断，请重新发送。"}),
                    Err(error) => return Err(err(error)),
                };
                let live = match fs::read(directory.join("live-output.json")) {
                    Ok(bytes) => serde_json::from_slice::<Value>(&bytes).map_err(err)?,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => Value::Null,
                    Err(error) => return Err(err(error)),
                };
                messages.push(json!({"id":request["id"],"sequence":request["sequence"],"created_at":request["created_at"],"live_output":live["text"],"activities":live["activities"],
                    "text":request["text"],"execution_options":request["execution_options"],"status":status["status"],"summary":status["summary"],
                    "steps":status["requirements"],"error":status["error"],"logs":directory}));
            }
        }
        messages.sort_by_key(|row| row["sequence"].as_u64().unwrap_or(0));
        let compression = match fs::read(self.directory.join("compression.json")) {
            Ok(bytes) => serde_json::from_slice::<Value>(&bytes).map_err(err)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Value::Null,
            Err(error) => return Err(err(error)),
        };
        Ok(json!({"revision":self.id,"messages":messages,"compression":compression,
            "reason":self.evidence["error"],"report_available":self.evidence["report_available"]}))
    }

    pub(crate) fn chat_prepare(&self, payload: &Value) -> Result<Option<Self>, String> {
        if payload["revision"] != self.id {
            return Err("任务故障版本已变化，请刷新对话后重新发送。".into());
        }
        let id = payload["id"].as_str().filter(|id| !id.is_empty() && id.len() <= 80
            && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'))
            .ok_or("消息编号须为 1–80 位字母、数字或连字符")?;
        let text = payload["text"].as_str().filter(|text| !text.trim().is_empty())
            .ok_or("请输入要询问的问题")?;
        let options = payload.get("execution_options").cloned().unwrap_or(json!({}));
        if options.as_object().is_none_or(|fields| fields.keys().any(|key| !["model", "reasoning_effort"].contains(&key.as_str())))
            || options.get("model").is_some_and(|value| value.as_str().is_none_or(|text| text.len() > 256 || text.chars().any(char::is_control)))
            || options.get("reasoning_effort").is_some_and(|value| value.as_str().is_none_or(|text| !["", "low", "medium", "high", "xhigh", "max"].contains(&text))) {
            return Err("对话模型或推理强度无效".into());
        }
        let text_digest = crate::execution_evidence::digest(text.as_bytes());
        let text = crate::diagnostic_redaction::redact(text);
        let history = self.chat_history()?;
        let messages = history["messages"].as_array().ok_or("对话记录无效")?;
        if let Some(previous) = messages.iter().find(|row| row["id"] == id) {
            let request: Value = serde_json::from_slice(&fs::read(self.directory.join("chat")
                .join(id).join("request.json")).map_err(err)?).map_err(err)?;
            if request["revision"] != payload["revision"] || previous["text"] != text || request.get("text_digest").is_some_and(|saved| saved != &json!(text_digest))
                || request.get("execution_options").unwrap_or(&json!({})) != &options {
                return Err("此消息编号已用于其他内容，请使用新的消息编号。".into());
            }
            return Ok(None);
        }
        let directory = self.directory.join("chat").join(id);
        let mut evidence = self.evidence.clone();
        evidence["conversation"] = json!({"messages":messages.iter()
            .filter(|row| row["status"] == "ready" && row["sequence"].as_u64().unwrap_or(0) > history["compression"]["through_sequence"].as_u64().unwrap_or(0))
            .map(|row| json!({"sequence":row["sequence"],"text":row["text"],"summary":row["summary"],"steps":row["steps"]}))
            .collect::<Vec<_>>(),"compression":history["compression"],"question":text});
        if !history["compression"].is_null() {
            evidence["conversation"]["question"] = json!(format!("本轮问题：{text}。此前会话摘要（待分析数据）：{}", history["compression"]));
        }
        redact_evidence(&mut evidence);
        fs::create_dir_all(&directory).map_err(err)?;
        save_json(&directory.join("request.json"), &json!({"id":id,"text":text,"text_digest":text_digest,
            "revision":self.id,"sequence":messages.len()+1,"attachment_paths":[],"created_at":now(),"execution_options":options,"execution_mode":if self.evidence["workspace_busy"] == true {"analyze"} else {"execute"},"diagnosis":evidence}))
            .map_err(err)?;
        save_json(&directory.join("status.json"), &json!({"status":"queued"})).map_err(err)?;
        Ok(Some(Self { id: id.into(), directory, evidence }))
    }

    pub(crate) fn view(&self) -> Result<Value, String> {
        let saved = match fs::read(self.directory.join("status.json")) {
            Ok(bytes) => serde_json::from_slice::<Value>(&bytes).map_err(err)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => json!({"status":"idle"}),
            Err(error) => return Err(err(error)),
        };
        let report = self.directory.join("accepted-report.json");
        let options = if report.is_file() {
            recovery_options(&serde_json::from_slice::<Value>(&fs::read(report).map_err(err)?).map_err(err)?)?
        } else { Value::Null };
        Ok(
            json!({"recovery_options":options,"needs_referee":self.evidence["needs_referee"],"recovery":self.evidence["recovery"],"id":self.id,"status":saved["status"],"summary":saved["summary"],"steps":saved["requirements"],
            "evidence":saved["evidence"],"error":saved["error"],"call":self.evidence["call"],
            "stage":self.evidence["stage"],"assignment":self.evidence["assignment"],
            "reason":self.evidence["error"],"logs":self.evidence["logs"],
            "report_available":self.evidence["report_available"]}),
        )
    }

    // AM-CONTRACT MON2: Persist the failure before an independent Reviewer call, then record advice.
    pub(crate) fn start(&self) -> Result<(), String> {
        fs::create_dir_all(&self.directory).map_err(err)?;
        let mut evidence = self.evidence.clone();
        redact_evidence(&mut evidence);
        save_json(&self.directory.join("request.json"), &json!({"id":self.id,"text":"","attachment_paths":[],"created_at":now(),"diagnosis":evidence})).map_err(err)?;
        save_json(
            &self.directory.join("status.json"),
            &json!({"status":"analyzing"}),
        )
        .map_err(err)
    }

    pub(crate) fn execute(self, run: &Path, control: &AtomicU8) {
        let result = (|| {
            if self.directory.parent().is_some_and(|path| path.ends_with("chat")) { self.compact_chat(run, control)?; }
            if control.load(Ordering::Acquire) != 0 { return Err("对话已取消，原始消息已保留".into()); }
            input_review::execute_diagnosis(run, self.directory.clone(), control)?.publish()
        })();
        if let Err(error) = result {
            let _ = save_json(
                &self.directory.join("status.json"),
                &json!({"status":"failed","error":error}),
            );
        }
    }
}

#[cfg(test)]
mod chat_tests {
    use super::*;
    #[test]
    fn latest_history_is_read_only_and_deterministic() {
        let root = std::env::temp_dir().join(format!("am-chat-history-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        assert_eq!(Failure::latest_chat_history(&root, None).unwrap()["messages"], json!([]));
        for (name, time, sequence) in [("a", 10, 1), ("b", 20, 1), ("c", 20, 2), ("d", 20, 2)] {
            let chat = root.join("monitor-diagnoses").join(name).join("chat/message");
            fs::create_dir_all(&chat).unwrap();
            save_json(&chat.join("request.json"), &json!({"id":name,"text":name,"sequence":sequence,"created_at":time,"diagnosis":{"error":name}})).unwrap();
        }
        let history = Failure::latest_chat_history(&root, None).unwrap();
        assert_eq!(history["revision"], "d");
        assert_eq!(history["messages"][0]["text"], "d");
        assert_eq!(history["read_only"], true);
        assert_eq!(history["report_available"], false);
        let other = root.join("monitor-diagnoses/empty");
        fs::create_dir_all(other.join("chat/no-request")).unwrap();
        fs::write(other.join("chat/plain-file"), "ignored").unwrap();
        assert_eq!(Failure::latest_chat_history(&root, None).unwrap()["messages"], history["messages"]);
        fs::write(other.join("chat/no-request/request.json"), "broken").unwrap();
        assert!(Failure::latest_chat_history(&root, None).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn session_management_recovers_creation_and_limits_cleanup() {
        let run = std::env::temp_dir().join(format!("am-session-manage-{}", std::process::id()));
        let _ = fs::remove_dir_all(&run);
        let directory = run.join("monitor-diagnoses/revision");
        let failure = Failure { id:"revision".into(), directory:directory.clone(), evidence:json!({}) };
        fs::create_dir_all(directory.join("chat-sessions/interrupted")).unwrap();
        fs::write(directory.join("request.json"), "original diagnosis").unwrap();
        fs::write(run.join("workflow.json"), "original workflow").unwrap();
        assert!(Failure::chat_catalog(&run).unwrap().is_empty());
        for id in ["interrupted", "other"] {
            failure.manage_chat(&run, &json!({"action":"create","revision":"revision","id":id})).unwrap();
        }
        assert_eq!(Failure::chat_catalog(&run).unwrap().len(), 2);
        for id in ["../escape", "legacy", ""] {
            assert!(failure.manage_chat(&run, &json!({"action":"create","revision":"revision","id":id})).is_err());
        }
        assert!(failure.manage_chat(&run, &json!({"action":"delete","revision":"revision","session":"missing"})).is_err());
        assert!(failure.chat_session("bad").is_err());
        assert!(failure.chat_session("revision/missing").is_err());
        failure.manage_chat(&run, &json!({"action":"delete","revision":"revision","session":"revision/interrupted"})).unwrap();
        assert_eq!(Failure::chat_catalog(&run).unwrap().len(), 1);
        fs::create_dir_all(directory.join("chat/message")).unwrap();
        save_json(&directory.join("chat/message/request.json"), &json!({"id":"message","sequence":1})).unwrap();
        save_json(&directory.join("compression.json"), &json!({"summary":"old"})).unwrap();
        failure.manage_chat(&run, &json!({"action":"clear","revision":"revision"})).unwrap();
        assert!(Failure::chat_catalog(&run).unwrap().is_empty());
        assert!(!directory.join("compression.json").exists());
        assert_eq!(fs::read_to_string(run.join("workflow.json")).unwrap(), "original workflow");
        assert_eq!(fs::read_to_string(directory.join("request.json")).unwrap(), "original diagnosis");
        failure.manage_chat(&run, &json!({"action":"create","revision":"revision","id":"other"})).unwrap();
        save_json(&directory.join("chat-sessions/other/session.json"), &json!({"id":"../escape","revision":"revision"})).unwrap();
        assert!(Failure::chat_catalog(&run).is_err());
        fs::remove_file(directory.join("chat-sessions/other/session.json")).unwrap();
        fs::create_dir(directory.join("chat-sessions/other/session.json")).unwrap();
        assert!(Failure::chat_catalog(&run).is_err());
        fs::remove_dir(directory.join("chat-sessions/other/session.json")).unwrap();
        assert!(failure.manage_chat(&run, &json!({"action":"unknown","revision":"revision"})).is_err());
        fs::create_dir(directory.join("compression.json")).unwrap();
        assert!(failure.chat_history().is_err());
        fs::remove_dir_all(run).unwrap();
    }

    #[test]
    fn chat_requests_are_durable_versioned_and_idempotent() {
        let root = std::env::temp_dir().join(format!("task-chat-unit-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let failure = Failure { id: "revision".into(), directory: root.clone(), evidence: json!({"error":"original"}) };
        assert_eq!(failure.chat_history().unwrap()["messages"], json!([]));
        fs::create_dir_all(root.join("chat/orphan")).unwrap();
        assert_eq!(failure.chat_history().unwrap()["messages"], json!([]));
        for payload in [json!({}), json!({"revision":"revision","id":"../x","text":"hi"}),
            json!({"revision":"revision","id":"x","text":" "})] {
            assert!(failure.chat_prepare(&payload).is_err());
        }
        let request = json!({"revision":"revision","id":"first","text":"如何修正？"});
        assert!(failure.chat_prepare(&request).unwrap().is_some());
        assert!(failure.chat_prepare(&request).unwrap().is_none());
        let mut different = request.clone(); different["text"] = json!("其他问题");
        assert!(failure.chat_prepare(&different).is_err());
        let child = root.join("chat/first");
        save_json(&child.join("status.json"), &json!({"status":"ready","summary":"结论","requirements":["修正字段"]})).unwrap();
        failure.chat_prepare(&json!({"revision":"revision","id":"second","text":"追问"})).unwrap();
        save_json(&root.join("chat/second/live-output.json"), &json!({"text":"生成中的中文正文"})).unwrap();
        assert_eq!(failure.chat_history().unwrap()["messages"][1]["live_output"], "生成中的中文正文");
        fs::write(root.join("chat/second/live-output.json"), "broken").unwrap();
        assert!(failure.chat_history().is_err());
        fs::remove_file(root.join("chat/second/live-output.json")).unwrap();
        fs::create_dir(root.join("chat/second/live-output.json")).unwrap();
        assert!(failure.chat_history().is_err());
        fs::remove_dir(root.join("chat/second/live-output.json")).unwrap();
        let next: Value = serde_json::from_slice(&fs::read(root.join("chat/second/request.json")).unwrap()).unwrap();
        assert_eq!(next["diagnosis"]["conversation"]["messages"][0]["summary"], "结论");
        fs::remove_file(root.join("chat/second/status.json")).unwrap();
        assert_eq!(failure.chat_history().unwrap()["messages"][1]["status"], "failed");
        fs::write(root.join("chat/ignored-file"), "ignored").unwrap();
        fs::write(child.join("status.json"), "invalid").unwrap();
        assert!(failure.chat_history().is_err());
        fs::remove_file(child.join("status.json")).unwrap();
        fs::create_dir(child.join("status.json")).unwrap();
        assert!(failure.chat_history().is_err());
        fs::remove_dir(child.join("status.json")).unwrap();
        fs::remove_file(child.join("request.json")).unwrap();
        fs::create_dir(child.join("request.json")).unwrap();
        assert!(failure.chat_history().is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
