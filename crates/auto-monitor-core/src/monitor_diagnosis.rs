//! Read-only Reviewer advice bound to an individual workflow failure.
use super::*;
use std::io::{Read, Seek, SeekFrom};

pub(crate) struct Failure {
    id: String,
    directory: PathBuf,
    evidence: Value,
}

fn log_tail(path: &Path) -> Option<String> {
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
    // AM-CONTRACT MON1: Identify a saved failure by its candidate, turn and report revision.
    pub(crate) fn read(run: &Path, fallback: &str) -> Result<Option<Self>, String> {
        let state = super::read(run)?;
        if state.active_since.is_some() {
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
        if execution["interruption"] == "stop requested" {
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
        let evidence = json!({"stage":checkpoint.phase,"failed_stage":state.failed_stage,"assignment":assignment,
            "call":state.calls,"binding":state.binding,"error":error,"report_draft":draft,
            "execution":{"interruption":execution["interruption"],"exit_code":execution["exit_code"],
                "configuration_error":execution["configuration_error"],"resource_error":execution["resource_error"],
                "resource_limit":execution["resource_limit"],"network_retry_exhausted":execution["network_retry_exhausted"]},
            "logs":log_dir,"stderr_tail":log_tail(&log_dir.join("stderr.log")),
            "report_available":draft["available"] == true});
        let directory = run.join("monitor-diagnoses").join(&id);
        Ok(Some(Self {
            id,
            directory,
            evidence,
        }))
    }

    pub(crate) fn view(&self) -> Result<Value, String> {
        let saved = match fs::read(self.directory.join("status.json")) {
            Ok(bytes) => serde_json::from_slice::<Value>(&bytes).map_err(err)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => json!({"status":"idle"}),
            Err(error) => return Err(err(error)),
        };
        Ok(
            json!({"id":self.id,"status":saved["status"],"summary":saved["summary"],"steps":saved["requirements"],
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
        let result = input_review::execute_diagnosis(run, self.directory.clone(), control)
            .and_then(input_review::Outcome::publish);
        if let Err(error) = result {
            let _ = save_json(
                &self.directory.join("status.json"),
                &json!({"status":"failed","error":error}),
            );
        }
    }
}
