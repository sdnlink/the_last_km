//! Built-in role guidance, embedded so installed programs need no source tree.
use serde_json::{json, Value};

struct Skill {
    name: &'static str,
    source: &'static str,
    document: &'static str,
}

macro_rules! skill {
    ($name:literal) => {
        Skill {
            name: $name,
            source: concat!("auto_monitor/skills/", $name, "/SKILL.md"),
            document: include_str!(concat!("../../../auto_monitor/skills/", $name, "/SKILL.md")),
        }
    };
}

const DECOMPOSITION: Skill = skill!("task-decomposition");
const EVIDENCE: Skill = skill!("review-evidence");
const RECOVERY: Skill = skill!("task-recovery");
const INTERFACE: Skill = skill!("interface-clarity");
const BROWSER: Skill = skill!("browser-acceptance");
const ENGINEERING: Skill = skill!("software-engineering");

fn entry(skill: &Skill) -> Value {
    let normalized = skill.document.replace("\r\n", "\n");
    let guidance = normalized
        .strip_prefix("---\n")
        .and_then(|text| text.split_once("\n---\n"))
        .map_or(normalized.as_str(), |(_, body)| body)
        .trim();
    json!({"name":skill.name,"source":skill.source,"sha256":crate::execution_evidence::digest(skill.document.as_bytes()),"guidance":guidance})
}

fn relevant_feedback(context: &Value) -> Vec<&Value> {
    let mut feedback = Vec::new();
    for key in ["requests", "feedback"] {
        if let Some(value) = context.get(key).filter(|value| !value.is_null()) {
            feedback.push(value);
        }
    }
    let id = context["task"]["id"].as_str().unwrap_or("");
    for key in [
        format!("/review/{id}"),
        "/recovery/referee".into(),
        "/execution/replan".into(),
    ] {
        let receipt = &context["receipts"][key];
        if receipt["task_id"].as_str().unwrap_or(id) == id {
            if let Some(requests) = receipt.get("requests") {
                feedback.push(requests);
            }
        }
    }
    feedback
}

fn contains_any(text: &str, words: &[&str], phrases: &[&str]) -> bool {
    let lowered = text.to_lowercase();
    phrases.iter().any(|phrase| lowered.contains(phrase))
        || lowered
            .split(|character: char| !character.is_alphanumeric() && character != '_')
            .any(|word| words.contains(&word))
}

/// Select from this role's current assignment and feedback, rather than logs,
/// workspace paths or unrelated completed assignments. No runtime file reads.
pub(crate) fn for_turn(context: &Value) -> Vec<Value> {
    if context["repair_only"] == true {
        // A report repair must not add business work or repeat observations.
        return Vec::new();
    }
    let stage = context["stage"].as_str().unwrap_or("");
    let planning = matches!(stage, "plan" | "plan_assignments" | "coverage");
    let executing = matches!(stage, "execute" | "merge_execute");
    let reviewing = matches!(stage, "review" | "merge_review");
    let feedback = relevant_feedback(context);
    let mut selected = Vec::new();
    if context["task_type"] == "code" && (planning || executing || reviewing) {
        selected.push(entry(&ENGINEERING));
    }
    if planning {
        selected.push(entry(&DECOMPOSITION));
    }
    if reviewing {
        selected.push(entry(&EVIDENCE));
    }
    if stage == "recover"
        || executing
            && (stage == "merge_execute"
                || context["task"]["kind"] == "verification"
                || context["report_error"]
                    .as_str()
                    .is_some_and(|text| !text.is_empty())
                || feedback.iter().any(|value| match value {
                    Value::Array(rows) => !rows.is_empty(),
                    Value::String(text) => !text.is_empty(),
                    Value::Object(rows) => !rows.is_empty(),
                    _ => false,
                }))
    {
        selected.push(entry(&RECOVERY));
    }
    let scope = if planning || context["task"].is_null() {
        let attachment_text: Vec<_> = context["attachments"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|attachment| attachment["text"].as_str())
            .collect();
        json!([
            context["requirement"],
            attachment_text,
            context["proposal"],
            feedback
        ])
    } else {
        json!([context["task"], feedback])
    }
    .to_string();
    if (planning || executing || reviewing)
        && contains_any(
            &scope,
            &["ui", "ux", "gui", "frontend", "layout"],
            &[
                "user interface",
                "graphical interface",
                "web interface",
                "interface-clarity",
                "界面",
                "前端",
                "布局",
                "页面",
            ],
        )
    {
        selected.push(entry(&INTERFACE));
    }
    if (executing || reviewing)
        && contains_any(
            &scope,
            &[
                "browser",
                "playwright",
                "chromium",
                "chrome",
                "viewport",
                "selenium",
                "puppeteer",
                "cypress",
                "webdriver",
                "webkit",
                "firefox",
            ],
            &["浏览器", "视口", "断点", "拖拽"],
        )
    {
        selected.push(entry(&BROWSER));
    }
    selected
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(context: Value) -> Vec<String> {
        for_turn(&context)
            .iter()
            .map(|skill| skill["name"].as_str().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn role_guidance_preserves_review_and_readonly_execution_responsibilities() {
        for stage in ["plan", "coverage"] {
            assert_eq!(
                names(json!({"stage":stage,"requirement":"前端界面与浏览器布局"})),
                ["task-decomposition", "interface-clarity"]
            );
        }
        for stage in ["review", "merge_review"] {
            assert_eq!(
                names(json!({"stage":stage,"task":{"objective":"界面刷新，Chrome 复现"}})),
                ["review-evidence", "interface-clarity", "browser-acceptance"]
            );
        }
        assert_eq!(
            names(json!({"stage":"recover","task":{"objective":"界面刷新，Chrome 复现"}})),
            ["task-recovery"]
        );
        for context in [
            json!({"stage":"execute","task":{"kind":"verification"}}),
            json!({"stage":"merge_execute","task":{"kind":"implementation"}}),
        ] {
            assert_eq!(names(context), ["task-recovery"]);
        }
        for stage in [
            "plan",
            "coverage",
            "execute",
            "review",
            "recover",
            "merge_execute",
            "merge_review",
            "waiting",
        ] {
            assert!(
                names(json!({"stage":stage,"repair_only":true,"requirement":"界面与浏览器"}))
                    .is_empty()
            );
        }
    }

    #[test]
    fn current_task_and_its_requests_control_optional_guidance() {
        let mut context = json!({"stage":"execute","requirement":"完整前端界面与浏览器测试","workspace":"/tmp/frontend/browser", "task":{"id":"API","objective":"实现数据库事务"},"receipts":{"/recovery/referee":{"task_id":"OLD","requests":["修改页面并补验浏览器"]}}});
        assert!(for_turn(&context).is_empty());
        context["receipts"]["/review/API"] =
            json!({"task_id":"API","requests":["修复页面刷新并在浏览器操作验收"]});
        assert_eq!(
            names(context),
            ["task-recovery", "interface-clarity", "browser-acceptance"]
        );
        assert!(names(json!({"stage":"execute","task":{"objective":"Rebuild uid registry and browserless API"}})).is_empty());
        assert!(names(json!({"stage":"execute","task":{"objective":"Implement network interface transaction API"}})).is_empty());
        assert_eq!(
            names(
                json!({"stage":"plan","requirement":"数据库事务","attachments":[{"path":"/tmp/frontend/browser.txt","text":"事务回滚要求"}]})
            ),
            ["task-decomposition"]
        );
        assert_eq!(
            names(
                json!({"stage":"plan","requirement":"读取附件需求","attachments":[{"text":"Redesign user interface navigation"}]})
            ),
            ["task-decomposition", "interface-clarity"]
        );
    }

    #[test]
    fn embedded_guidance_has_source_identity_and_preserves_the_user_interface_rule() {
        for skill in [&DECOMPOSITION, &EVIDENCE, &RECOVERY, &INTERFACE, &BROWSER,
            &ENGINEERING,
        ] {
            let entry = entry(skill);
            let body = entry["guidance"].as_str().unwrap();
            assert!(body.starts_with('#'));
            assert!(!body.contains("\ndescription:"));
            assert_eq!(entry["sha256"].as_str().unwrap().len(), 64);
            assert!(entry["source"].as_str().unwrap().ends_with("/SKILL.md"));
        }
        let interface = entry(&INTERFACE);
        let body = interface["guidance"].as_str().unwrap();
        for required in [
            "砍掉标语、提示文字和次要标签",
            "UX",
            "DX",
            "AX",
            "不能弄坏任何东西",
        ] {
            assert!(body.contains(required));
        }
        let windows_document = Skill {
            name: "windows-document",
            source: "SKILL.md",
            document:
                "---\r\nname: windows-document\r\n---\r\n\r\n# Guidance\r\nApply current scope.\r\n",
        };
        assert_eq!(
            entry(&windows_document)["guidance"],
            "# Guidance\nApply current scope."
        );
    }

    #[test]
    fn engineering_guidance_follows_code_tasks_and_does_not_expand_report_repairs() {
        for stage in [
            "plan",
            "plan_assignments",
            "coverage",
            "execute",
            "review",
            "merge_execute",
            "merge_review",
        ] {
            let context = json!({"stage":stage,"task_type":"code"});
            assert!(names(context.clone()).contains(&"software-engineering".into()));
            let mut repair = context;
            repair["repair_only"] = json!(true);
            assert!(names(repair).is_empty());
        }
        for task_type in ["documentation", "design", "deployment", "other"] {
            assert!(!names(json!({"stage":"execute","task_type":task_type}))
                .contains(&"software-engineering".into()));
        }
        for stage in ["recover", "arbitrate", "waiting"] {
            assert!(!names(json!({"stage":stage,"task_type":"code"}))
                .contains(&"software-engineering".into()));
        }
    }
}
