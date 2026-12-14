use serde_json::{Map, Value};
use std::fmt;

pub const VERSION: i64 = 1;

/// Unwrap CLI envelopes while retaining the returned role report verbatim.
pub fn extract_native_output(output: &str) -> String {
    fn text(value: &Value) -> Option<String> {
        if value.get("action").is_some() && value.get("version").is_some() {
            return Some(value.to_string());
        }
        for key in ["result", "response", "text"] {
            if let Some(text) = value[key].as_str() {
                return Some(text.into());
            }
        }
        if value["item"]["type"] == "agent_message" {
            return value["item"]["text"].as_str().map(Into::into);
        }
        if let Some(parts) = value["message"]["content"].as_array() {
            let output: String = parts.iter().filter_map(|v| v["text"].as_str()).collect();
            if !output.is_empty() {
                return Some(output);
            }
        }
        None
    }
    let result = serde_json::from_str::<Value>(output)
        .ok()
        .and_then(|value| text(&value))
        .or_else(|| {
            output.lines().rev().find_map(|line| {
                serde_json::from_str::<Value>(line)
                    .ok()
                    .and_then(|v| text(&v))
            })
        })
        .unwrap_or_else(|| output.into());
    let result = result.trim();
    if result.starts_with("```") && result.ends_with("```") {
        if let Some(start) = result.find('\n') {
            return result[start + 1..result.len() - 3].trim().into();
        }
    }
    result.into()
}
const MAX_REPORT_BYTES: usize = 2 * 1024 * 1024;
const MAX_ITEMS: usize = 200;
const MAX_STRING_CHARS: usize = 16_000;
const REQUIRED_FIELDS: &[&str] = &[
    "version",
    "action",
    "summary",
    "task_id",
    "candidate_id",
    "wait_condition",
    "input_revision",
    "requests",
    "evidence",
    "blockers",
    "module_ids",
    "retired_task_ids",
    "plan",
    "modules",
    "execution_results",
    "issue_resolutions",
];
const STRING_FIELDS: &[&str] = &[
    "summary",
    "task_id",
    "candidate_id",
    "wait_condition",
    "input_revision",
];
const STRING_ARRAY_FIELDS: &[&str] = &[
    "requests",
    "evidence",
    "blockers",
    "module_ids",
    "retired_task_ids",
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProtocolStage {
    Plan,
    Execute,
    Review,
    Coverage,
    Recover,
    Rebuttal,
    Arbitrate,
}

impl ProtocolStage {
    pub(crate) fn allows(self, action: &str) -> bool {
        match self {
            Self::Plan => matches!(action, "dispatch" | "wait"),
            Self::Execute => matches!(action, "submit" | "replan" | "wait" | "request_change"),
            Self::Review => matches!(
                action,
                "accept" | "revise" | "dispatch" | "wait" | "request_change"
            ),
            Self::Coverage => matches!(action, "accept" | "revise"),
            Self::Recover => matches!(
                action,
                "retry_worker" | "retry_reviewer" | "replan" | "wait" | "escalate"
            ),
            Self::Rebuttal => matches!(action, "respond" | "request_change"),
            Self::Arbitrate => matches!(action, "rule" | "request_check" | "escalate"),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExpectedBindings<'a> {
    pub task_id: &'a str,
    pub candidate_id: &'a str,
    pub input_revision: &'a str,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProtocolReport {
    value: Value,
}

impl ProtocolReport {
    pub fn value(&self) -> &Value {
        &self.value
    }

    pub fn into_value(self) -> Value {
        self.value
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProtocolError {
    InvalidJson(String),
    InvalidFormat(String),
    UnsupportedVersion,
    InvalidAction,
    BindingMismatch,
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidJson(message) => write!(f, "invalid JSON: {message}"),
            Self::InvalidFormat(message) => write!(f, "invalid report format: {message}"),
            Self::UnsupportedVersion => write!(f, "unsupported protocol version"),
            Self::InvalidAction => write!(f, "action is not allowed in this protocol stage"),
            Self::BindingMismatch => {
                write!(f, "task_id, candidate_id, or input_revision does not match")
            }
        }
    }
}

impl std::error::Error for ProtocolError {}

/// Parse and validate a role report's top-level wire contract.
///
/// This function does not execute report commands, read evidence paths, validate
/// nested task contracts, or advance application state.
pub fn parse_report(
    raw_json: &str,
    stage: ProtocolStage,
    expected: ExpectedBindings<'_>,
) -> Result<ProtocolReport, ProtocolError> {
    if raw_json.len() > MAX_REPORT_BYTES {
        return Err(invalid("report exceeds 2 MiB"));
    }
    let mut value: Value = serde_json::from_str(raw_json)
        .map_err(|error| ProtocolError::InvalidJson(error.to_string()))?;
    let object = value
        .as_object_mut()
        .ok_or_else(|| invalid("report must be a JSON object"))?;

    // Historical v1 reports may omit this additive field.
    object
        .entry("retired_task_ids")
        .or_insert_with(|| Value::Array(Vec::new()));

    let expected_fields: std::collections::BTreeSet<&str> =
        REQUIRED_FIELDS.iter().copied().collect();
    let actual_fields: std::collections::BTreeSet<&str> =
        object.keys().map(String::as_str).collect();
    if !expected_fields.is_subset(&actual_fields)
        || actual_fields.difference(&expected_fields).any(|field| {
            ![
                "wait_probe",
                "spec",
                "spec_version",
                "claims",
                "issues",
                "issue_closures",
                "acceptance_evidence",
                "responses",
                "rulings",
                "change_request",
                "change_ruling",
                "check_request",
                "bug",
                "diagnosis",
                "design",
                "acceptance_tests",
            ]
            .contains(field)
        })
    {
        return Err(invalid(
            "required fields are missing or unknown fields are present",
        ));
    }

    if object.get("version").and_then(Value::as_i64) != Some(VERSION) {
        return Err(ProtocolError::UnsupportedVersion);
    }
    let action = object
        .get("action")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("action must be a string"))?;
    if !stage.allows(action) {
        return Err(ProtocolError::InvalidAction);
    }

    for field in STRING_FIELDS {
        let text = object
            .get(*field)
            .and_then(Value::as_str)
            .ok_or_else(|| invalid(format!("{field} must be a string")))?;
        validate_text(field, text)?;
    }
    if object["summary"].as_str().unwrap().trim().is_empty() {
        return Err(invalid("summary must describe the current conclusion"));
    }
    if object["task_id"] != expected.task_id
        || object["candidate_id"] != expected.candidate_id
        || object["input_revision"] != expected.input_revision
    {
        return Err(ProtocolError::BindingMismatch);
    }

    for field in STRING_ARRAY_FIELDS {
        let values = object
            .get(*field)
            .and_then(Value::as_array)
            .ok_or_else(|| invalid(format!("{field} must be an array of strings")))?;
        if values.len() > MAX_ITEMS {
            return Err(invalid(format!("{field} exceeds {MAX_ITEMS} items")));
        }
        for value in values {
            let text = value
                .as_str()
                .ok_or_else(|| invalid(format!("{field} must contain only strings")))?;
            validate_text(field, text)?;
        }
    }
    validate_array_limit(object, "plan", Some(MAX_ITEMS))?;
    validate_array_limit(object, "modules", None)?;
    validate_array_limit(object, "execution_results", Some(MAX_ITEMS))?;
    validate_array_limit(object, "issue_resolutions", None)?;

    if action == "wait" && object["wait_condition"].as_str().unwrap().trim().is_empty() {
        return Err(invalid("wait requires a specific wait_condition"));
    }
    if let Some(probe) = object.get("wait_probe").filter(|probe| !probe.is_null()) {
        if action != "wait" {
            return Err(invalid("wait_probe requires the wait action"));
        }
        crate::native_wait::WaitProbe::from_report(probe).map_err(invalid)?;
    }
    if (action == "revise" && !object.contains_key("issues")) || matches!(action, "replan" | "escalate") {
        let requests = object["requests"].as_array().unwrap();
        if !requests
            .iter()
            .any(|request| request.as_str().is_some_and(|text| !text.trim().is_empty()))
        {
            return Err(invalid(format!(
                "{action} requires a concrete request in requests"
            )));
        }
    }

    Ok(ProtocolReport { value })
}

fn validate_array_limit(
    object: &Map<String, Value>,
    field: &str,
    max: Option<usize>,
) -> Result<(), ProtocolError> {
    let values = object
        .get(field)
        .and_then(Value::as_array)
        .ok_or_else(|| invalid(format!("{field} must be an array")))?;
    if max.is_some_and(|limit| values.len() > limit) {
        return Err(invalid(format!("{field} exceeds {} items", max.unwrap())));
    }
    Ok(())
}

fn validate_text(field: &str, text: &str) -> Result<(), ProtocolError> {
    if text.chars().count() > MAX_STRING_CHARS || text.contains('\0') {
        return Err(invalid(format!(
            "{field} must be at most {MAX_STRING_CHARS} characters and contain no NUL"
        )));
    }
    Ok(())
}

fn invalid(message: impl Into<String>) -> ProtocolError {
    ProtocolError::InvalidFormat(message.into())
}
