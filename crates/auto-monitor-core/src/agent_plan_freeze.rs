//! Materialize Reviewer-approved assignments before the first implementation turn.
use super::*;
use crate::agent_workflow::history::{hex, output, ref_head, safe_path};
use crate::execution_evidence::digest;
use crate::storage::save_text;

const PENDING: &str = "/planning/freeze-pending";
pub(super) const FROZEN: &str = "/planning/design-freeze";
const INPUT: &str = "/planning/raw-requirement";

#[derive(Deserialize, Serialize)]
struct Freeze {
    version: u8,
    plan: Value,
    baselines: BTreeMap<String, String>,
}

#[derive(Serialize)]
struct Material {
    assignment: String,
    number: String,
    requirement: String,
    design: String,
}

// AM-CONTRACT FRZ-04: 保存进入 Reviewer 需求阶段的原始输入，原版本只写一次。
pub(super) fn record_input(state: &WorkflowState, checkpoint: &mut RunCheckpoint) {
    if state.config.task_type != "code"
        || checkpoint.phase != RunPhase::Plan
        || checkpoint
            .receipts
            .get(INPUT)
            .is_some_and(|input| input["input_revision"] == state.binding.input_revision)
    {
        return;
    }
    checkpoint.receipts.insert(
        INPUT.into(),
        json!({"input_revision":state.binding.input_revision,
        "requirement":state.config.requirement,"attachments":state.config.attachments}),
    );
}

// AM-CONTRACT FRZ-01: 绑定审核通过的规格及派单；有结构化需求时沿用 Reviewer 编号，旧合同无 spec 时按派单编号冻结，不补写需求或批准；历史事务保持原文。
pub(crate) fn prepare(
    checkpoint: &mut RunCheckpoint,
    proposal: &Value,
    review: &Value,
) -> Result<(), String> {
    let spec = crate::workflow_contract::context_for_approval(checkpoint)["spec"].clone();
    let numbered = spec["requirements"].is_array();
    let assignments = checkpoint
        .tasks
        .iter()
        .filter(|task| !checkpoint.accepted.contains(&task.id))
        .enumerate()
        .map(|(index, task)| {
            let mut row = json!({"contract":task});
            if !numbered { row["number"] = json!(format!("T-{}", index + 1)); }
            row
        })
        .collect::<Vec<_>>();
    let mut snapshot = json!({
        "binding":checkpoint.binding,
        "numbered_requirements":numbered,
        "input":checkpoint.receipts.get(INPUT),
        "spec":spec,
        "checks":checkpoint.receipts.get(crate::workflow_contract::CHECKS),
        "worker":{"design":proposal["design"],"diagnosis":proposal["diagnosis"]},
        "reviewer":{"action":review["action"],"summary":review["summary"],"evidence":review["evidence"]},
        "design_review":checkpoint.receipts.get(super::design_review::RECEIPT).filter(|receipt|
            receipt["proposal"] == digest(proposal.to_string().as_bytes())),
        "assignments":assignments
    });
    if super::worker_design::required(checkpoint) {
        snapshot["per_item_design_version"] = json!(1);
    }
    checkpoint.receipts.insert(PENDING.into(), snapshot);
    Ok(())
}

// AM-CONTRACT TTRACE-01: 从已校验规格派生安全的 T 编号索引。
fn requirement_rows(spec: &Value) -> Result<BTreeMap<String, &Value>, String> {
    spec["requirements"]
        .as_array()
        .ok_or("冻结回执缺少 Reviewer 需求")?
        .iter()
        .map(|row| {
            let id = row["id"].as_str()
                .filter(|id| crate::workflow_contract::is_numbered(id, "R"))
                .ok_or("冻结回执包含无效 Reviewer 需求编号")?;
            Ok((crate::workflow_contract::requirement_number(id), row))
        })
        .collect()
}

// AM-CONTRACT TTRACE-02: 以同一冻结行和编号生成逐条需求页。
fn requirement_text(number: &str, requirement: &Value) -> Result<String, String> {
    Ok(format!(
        "# {number} 需求\n\n````json\n{}\n````\n",
        serde_json::to_string_pretty(requirement).map_err(err)?
    ))
}

// AM-CONTRACT TTRACE-03: 在调用 Worker 前保存输入版本绑定的需求页，写入冲突时留存原文。
pub(super) fn persist_requirements(directory: &Path, checkpoint: &mut RunCheckpoint) -> Result<bool, String> {
    use crate::workflow_contract::{context_for_approval, planning_spec, WORK_PLAN};
    let Some(plan) = planning_spec(checkpoint) else {
        return Ok(false);
    };
    let approval = context_for_approval(checkpoint);
    let spec = &approval["spec"];
    let version = spec["version"].as_str()
        .filter(|version| version.len() == 64 && hex(version))
        .ok_or("需求规格版本无效")?;
    let requirements = format!("planning/requirements/{version}/docs/requirements");
    let root = directory.join(&requirements);
    safe_path(&root)?;
    fs::create_dir_all(&root).map_err(err)?;
    let mut documents = BTreeMap::new();
    for (number, row) in requirement_rows(spec)? {
        let relative = format!("{requirements}/{number}.md");
        let text = requirement_text(&number, row)?;
        write_once(&directory.join(&relative), text.as_bytes())?;
        documents.insert(number, json!({"path":relative,"sha256":digest(text.as_bytes())}));
    }
    let documents = json!(documents);
    if plan["documents"] == documents {
        return Ok(false);
    }
    checkpoint.receipts.get_mut(WORK_PLAN).expect("existing planning receipt")["documents"] = documents;
    Ok(true)
}

// AM-CONTRACT TTRACE-07: 返回当前派单对应的冻结编号和材料位置，供只读评审和开发交接引用。
pub(super) fn task_design(checkpoint: &RunCheckpoint) -> Option<Value> {
    let freeze = checkpoint.receipts.get(FROZEN)
        .filter(|freeze| freeze["input_revision"] == checkpoint.binding.input_revision)?;
    let task = checkpoint.next_pending()?;
    let assignment = freeze["assignments"].get(&task.id)?;
    Some(json!({
        "directory":freeze["directory"],"tag":freeze["tag"],"design":freeze["design"],
        "requirement_numbers":assignment["requirement_numbers"]
    }))
}

// AM-CONTRACT TTRACE-05: 用冻结验收项把原需求编号绑定到派单，保持确定顺序。
fn task_requirements<'a>(
    task: &Value,
    rows: &'a BTreeMap<String, &Value>,
) -> Result<Vec<&'a str>, String> {
    let criteria = task["criterion_ids"].as_array().ok_or("冻结派单缺少验收编号")?;
    let numbers: Vec<_> = rows.iter()
        .filter(|(number, row)| criteria.contains(&row["criterion_id"])
            && task["requirement_number"].as_str().is_none_or(|target| target == *number))
        .map(|(number, _)| number.as_str())
        .collect();
    if numbers.is_empty() {
        return Err("冻结派单未关联 Reviewer 需求".into());
    }
    Ok(numbers)
}

// AM-CONTRACT TTRACE-04: 写入以 Reviewer 编号命名的需求页，按同一编号汇集审核通过的详设。
fn numbered_materials(
    root: &Path,
    freeze: &Freeze,
    design: &mut String,
) -> Result<BTreeMap<String, Value>, String> {
    let requirements = requirement_rows(&freeze.plan["spec"])?;
    let mut sections: BTreeMap<_, Vec<_>> = requirements.keys()
        .map(|number| (number.as_str(), Vec::new()))
        .collect();
    let mut assignments = BTreeMap::new();
    let rows = freeze.plan["assignments"].as_array().ok_or("冻结记录缺少派单")?;
    for row in rows {
        let task = &row["contract"];
        let id = task["id"].as_str().ok_or("冻结记录缺少派单编号")?;
        let numbers = task_requirements(task, &requirements)?;
        for number in &numbers {
            sections.get_mut(number).expect("section for each known requirement").push(task);
        }
        assignments.insert(id.to_owned(), json!({
            "number":numbers[0],
            "requirements":format!("docs/requirements/{}.md", numbers[0]),
            "requirement_numbers":numbers
        }));
    }
    for (number, row) in &requirements {
        let contents = requirement_text(number, row)?;
        write_once(&root.join(format!("docs/requirements/{number}.md")), contents.as_bytes())?;
        let section = if freeze.plan["per_item_design_version"] == 1 {
            let review = &freeze.plan["design_review"]["requirements"][number];
            json!({"detail":review["detail"],"review":review["review"],
                "assignments":sections[number.as_str()]})
        } else {
            json!(sections[number.as_str()])
        };
        design.push_str(&format!(
            "\n## {number} 详设\n\n````json\n{}\n````\n",
            serde_json::to_string_pretty(&section).map_err(err)?
        ));
    }
    Ok(assignments)
}

fn materials(freeze: &Freeze) -> Result<Vec<Material>, String> {
    let rows = freeze.plan["assignments"]
        .as_array()
        .ok_or("冻结记录缺少派单")?;
    let mut entries = Vec::with_capacity(rows.len());
    for row in rows {
        let task = &row["contract"];
        let number = row["number"]
            .as_str()
            .filter(|number| {
                number
                    .strip_prefix("T-")
                    .and_then(|n| n.parse::<usize>().ok())
                    .is_some_and(|n| n > 0)
                    && number.bytes().skip(2).all(|b| b.is_ascii_digit())
            })
            .ok_or("冻结记录的 T 编号无效")?;
        let assignment = task["id"].as_str().ok_or("冻结记录缺少派单编号")?;
        let criteria = task["criterion_ids"]
            .as_array()
            .ok_or("冻结派单缺少验收编号")?;
        let requirements = freeze.plan["spec"]["requirements"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|item| criteria.contains(&item["criterion_id"]))
            .cloned()
            .collect::<Vec<_>>();
        let requirement = json!({"assignment":assignment,"objective":task["objective"],
            "depends_on":task["depends_on"],"criterion_ids":criteria,"requirements":requirements});
        entries.push(Material {
            assignment: assignment.into(),
            number: number.into(),
            requirement: format!(
                "# {number} 需求\n\n````json\n{}\n````\n",
                serde_json::to_string_pretty(&requirement).map_err(err)?
            ),
            design: format!(
                "## {number} 详设\n\n````json\n{}\n````\n",
                serde_json::to_string_pretty(task).map_err(err)?
            ),
        });
    }
    Ok(entries)
}

fn write_once(path: &Path, bytes: &[u8]) -> Result<(), String> {
    safe_path(path)?;
    match fs::read(path) {
        Ok(saved) if saved == bytes => Ok(()),
        Ok(_) => Err(format!("冻结文件内容不匹配：{}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            save_text(path, bytes).map_err(err)
        }
        Err(error) => Err(err(error)),
    }
}

fn tag_payload(reference: &str, head: &str, sha: &str) -> Result<String, String> {
    if !hex(head) {
        return Err("冻结基线的 Git 提交号无效".into());
    }
    let name = reference
        .strip_prefix("refs/tags/")
        .ok_or("冻结标签引用无效")?;
    // A fixed tagger field makes the tag object deterministic across recovery.
    // The private freeze JSON records the input and the per-repository revisions.
    Ok(format!("object {head}\ntype commit\ntag {name}\ntagger Auto Monitor <auto-monitor@localhost> 1 +0000\n\n冻结详设 {sha}\n"))
}

fn tag(root: &Path, reference: &str, head: &str, sha: &str) -> Result<(), String> {
    let payload = tag_payload(reference, head, sha)?;
    let object = output(root, &["mktag"], Some(payload.as_bytes()))?;
    let existing = ref_head(root, reference)?;
    if existing.is_none() {
        let created = output(
            root,
            &["update-ref", reference, &object, &"0".repeat(object.len())],
            None,
        );
        if ref_head(root, reference)?.as_deref() != Some(object.as_str()) {
            created?;
            return Err("冻结标签写入后发生变化，已保留原候选".into());
        }
    } else if existing.as_deref() != Some(object.as_str()) {
        return Err("冻结标签已指向其他对象，已保留原候选".into());
    }
    Ok(())
}

// AM-CONTRACT TRACE-01: 发布前只读核对原冻结材料、当前派单及 Git 标签。
pub(super) fn verify_delivery(
    directory: &Path,
    state: &WorkflowState,
    checkpoint: &RunCheckpoint,
    task: &crate::run_checkpoint::RunTask,
) -> Result<Option<Value>, String> {
    let Some(receipt) = checkpoint.receipts.get(FROZEN) else {
        return Ok(None);
    };
    if receipt["input_revision"] != state.binding.input_revision {
        return Err("当前需求版本缺少对应的详设冻结记录".into());
    }
    let required_string = |value: &Value| {
        value
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| "冻结回执缺少必填字段".to_owned())
    };
    let location = required_string(&receipt["directory"])?;
    let id = location
        .strip_prefix("planning/")
        .filter(|id| id.len() == 64 && hex(id))
        .ok_or("冻结目录标识无效")?;
    let root = directory.join(&location);
    let input = root.join("freeze.json");
    safe_path(&input)?;
    let metadata = fs::metadata(&input).map_err(err)?;
    if !metadata.is_file() {
        return Err("冻结输入须为普通文件".into());
    }
    let bytes = fs::read(&input).map_err(err)?;
    let freeze: Freeze = serde_json::from_slice(&bytes).map_err(err)?;
    let sha = digest(&bytes);
    if freeze.version != 1
        || sha != receipt["sha256"]
        || id != digest(&serde_json::to_vec(&freeze.plan).map_err(err)?)
        || freeze.plan["binding"]["input_revision"] != state.binding.input_revision
    {
        return Err("冻结输入或摘要发生变化".into());
    }
    let row = &receipt["assignments"][&task.id];
    let current = serde_json::to_value(task).map_err(err)?;
    let numbered = freeze.plan["numbered_requirements"] == true;
    if numbered && freeze.plan["spec"]["version"] != *crate::workflow_contract::version(checkpoint) {
        return Err("冻结详设属于其他需求规格版本".into());
    }
    let saved = freeze.plan["assignments"].as_array()
        .and_then(|rows| rows.iter().find(|row| row["contract"] == current))
        .ok_or("当前派单与已审核的冻结合同不同")?;
    let number = required_string(&row["number"])?;
    let numbers = if numbered {
        let requirements = requirement_rows(&freeze.plan["spec"])?;
        let numbers = task_requirements(&current, &requirements)?;
        if json!(numbers) != row["requirement_numbers"] || numbers[0] != number {
            return Err("冻结回执的 Reviewer 需求编号与派单不同".into());
        }
        for id in &numbers {
            let text = requirement_text(id, requirements[*id])?;
            verify_document(&root, &format!("docs/requirements/{id}.md"), &json!(digest(text.as_bytes())))?;
        }
        json!(numbers)
    } else {
        if saved["number"] != number {
            return Err("当前派单与已审核的冻结合同不同".into());
        }
        if receipt.get("documents").is_some() {
            verify_document(&root, &format!("docs/requirements/{number}.md"), &row["document"])?;
        }
        Value::Null
    };
    if let Some(documents) = receipt.get("documents").or_else(|| numbered.then_some(&Value::Null)) {
        verify_document(&root, "docs/design/design.md", &documents["design"])?;
        verify_document(&root, "docs/raw/REQ-1.md", &documents["raw"])?;
    }
    let reference = format!("refs/tags/auto-monitor/design/{sha}");
    let head = freeze.baselines.get("main").ok_or("冻结回执缺少主仓基线")?;
    let repository = state.repository("main")?;
    let payload = tag_payload(&reference, head, &sha)?;
    if receipt["tag"] != reference
        || output(
            &repository.source_root,
            &["cat-file", "tag", &reference],
            None,
        )? != payload.trim_end()
    {
        return Err("Git 标签与已审核的冻结记录不同".into());
    }
    let mut link = json!({"tag":reference,"number":number,"directory":location,"sha256":sha});
    if numbered {
        link["requirement_numbers"] = numbers;
    }
    Ok(Some(link))
}

// AM-CONTRACT TTRACE-06: 复核冻结目录中的常规文件与预期摘要，读取失败时停止发布。
fn verify_document(root: &Path, path: &str, expected: &Value) -> Result<(), String> {
    let file = root.join(path);
    safe_path(&file)?;
    if crate::execution_evidence::file_hash(&file)? != *expected {
        return Err(format!("冻结文档内容发生变化：{path}"));
    }
    Ok(())
}

// AM-CONTRACT FRZ-02: 先冻结材料，再登记标签；恢复时重用事务基线，冲突不覆盖。
pub(super) fn persist(
    directory: &Path,
    state: &WorkflowState,
    checkpoint: &mut RunCheckpoint,
) -> Result<bool, String> {
    let Some(plan) = checkpoint.receipts.get(PENDING) else {
        return Ok(false);
    };
    if plan["binding"]["input_revision"] != state.binding.input_revision {
        return Err("待冻结详设与当前需求版本不一致".into());
    }
    let id = digest(&serde_json::to_vec(plan).map_err(err)?);
    let relative = format!("planning/{id}");
    let root = directory.join(&relative);
    let input = root.join("freeze.json");
    safe_path(&input)?;
    for suffix in ["docs/raw", "docs/requirements", "docs/design"] {
        let path = root.join(suffix);
        safe_path(&path)?;
        fs::create_dir_all(path).map_err(err)?;
    }
    let baselines = state
        .repository_workspaces
        .iter()
        .map(|(id, repo)| {
            git(&repo.workspace, &["rev-parse", "HEAD"]).map(|commit| (id.clone(), commit))
        })
        .collect::<Result<BTreeMap<_, _>, _>>()?;
    let interrupted = input.exists();
    let freeze: Freeze = if interrupted {
        if !fs::metadata(&input).map_err(err)?.is_file() {
            return Err("冻结输入须为普通文件".into());
        }
        let saved: Freeze = serde_json::from_slice(&fs::read(&input).map_err(err)?).map_err(err)?;
        if saved.baselines != baselines {
            return Err("冻结期间工作副本基线发生变化，已保留原记录".into());
        }
        saved
    } else {
        Freeze {
            version: 1,
            plan: plan.clone(),
            baselines,
        }
    };
    if freeze.version != 1 || freeze.plan != *plan {
        return Err("冻结事务与已审核计划不同，已保留原记录".into());
    }
    let head = freeze.baselines.get("main").ok_or("冻结事务缺少主仓基线")?;
    let mut canonical = serde_json::to_vec(&freeze).map_err(err)?;
    canonical.push(b'\n');
    let sha = digest(&canonical);
    write_once(&input, &canonical)?;
    let raw = "docs/raw/REQ-1.md";
    let raw_text = format!(
        "# 原始需求\n\n````json\n{}\n````\n",
        serde_json::to_string_pretty(&plan["input"]).map_err(err)?
    );
    write_once(&root.join(raw), raw_text.as_bytes())?;
    let mut design = format!(
        "# 已审核详设\n\n````json\n{}\n````\n",
        serde_json::to_string_pretty(&if plan["design_review"].is_object() {
            json!({"worker":plan["worker"],"reviewer":plan["reviewer"],"design_review":plan["design_review"]})
        } else {
            json!({"worker":plan["worker"],"reviewer":plan["reviewer"]})
        })
            .map_err(err)?
    );
    let paths = if plan["numbered_requirements"] == true {
        numbered_materials(&root, &freeze, &mut design)?
    } else {
        let mut paths = BTreeMap::new();
        for entry in materials(&freeze)? {
            let path = format!("docs/requirements/{}.md", entry.number);
            write_once(&root.join(&path), entry.requirement.as_bytes())?;
            design.push('\n');
            design.push_str(&entry.design);
            paths.insert(
                entry.assignment,
                json!({"number":entry.number,"requirements":path,"document":digest(entry.requirement.as_bytes())}),
            );
        }
        paths
    };
    write_once(&root.join("docs/design/design.md"), design.as_bytes())?;
    let repository = state.repository("main")?;
    let reference = format!("refs/tags/auto-monitor/design/{sha}");
    tag(&repository.source_root, &reference, head, &sha)?;
    let receipt = json!({"version":1,"input_revision":state.binding.input_revision,"directory":relative,
        "tag":reference,"sha256":sha,"baselines":freeze.baselines,"assignments":paths,"requirements":raw,"design":"docs/design/design.md",
        "documents":{"design":digest(design.as_bytes()),"raw":digest(raw_text.as_bytes())}});
    checkpoint.receipts.remove(PENDING);
    checkpoint.receipts.insert(FROZEN.into(), receipt.clone());
    checkpoint
        .receipts
        .insert(format!("{FROZEN}/{id}"), receipt);
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn freeze_preparation_uses_spec_capabilities_and_keeps_accepted_history() {
        let project = super::super::project_pipeline::edge_tests::Project::new();
        let state = project.state();
        for numbered in [false, true] {
            let mut checkpoint: RunCheckpoint = serde_json::from_value(json!({
                "binding":state.binding,"phase":"coverage",
                "tasks":[{"id":"OLD","depends_on":[]},{"id":"PREP","depends_on":["OLD"]}],
                "accepted":["OLD"],"budget":{"authorized":{},"used":{}},"receipts":{}
            })).unwrap();
            let spec = json!({"input_revision":state.binding.input_revision,
                "requirements":[{"id":"R7","criterion_id":"main:1"}]});
            if numbered { checkpoint.receipts.insert("/contract/spec".into(), spec.clone()); }
            let original = checkpoint.clone();
            prepare(&mut checkpoint, &json!({}), &json!({"action":"accept"})).unwrap();
            let frozen = &checkpoint.receipts[PENDING];
            assert_eq!(frozen["numbered_requirements"], numbered);
            assert_eq!(frozen["spec"], if numbered { spec } else { Value::Null });
            assert_eq!(frozen["assignments"][0]["contract"], json!(original.tasks[1]));
            assert_eq!(frozen["assignments"][0]["number"], if numbered { Value::Null } else { json!("T-1") });
            assert_eq!(checkpoint.accepted, original.accepted);
            assert_eq!(checkpoint.budget, original.budget);
            let first = frozen.clone();
            prepare(&mut checkpoint, &json!({}), &json!({"action":"accept"})).unwrap();
            assert_eq!(checkpoint.receipts[PENDING], first);
        }
    }

    #[test]
    fn freeze_input_must_remain_a_regular_file_for_resume_and_delivery() {
        let project = super::super::project_pipeline::edge_tests::Project::new();
        let state = project.state();
        let mut checkpoint: RunCheckpoint = serde_json::from_value(json!({
            "binding":state.binding,"phase":"review","tasks":[],"accepted":[],
            "budget":{"authorized":{},"used":{}},"receipts":{}
        })).unwrap();
        let plan = json!({"binding":state.binding});
        let location = format!("planning/{}", digest(&serde_json::to_vec(&plan).unwrap()));
        fs::create_dir_all(project.0.join(&location).join("freeze.json")).unwrap();
        checkpoint.receipts.insert(PENDING.into(), plan);
        let error = persist(&project.0, &state, &mut checkpoint).unwrap_err();
        assert!(error.contains("冻结输入须为普通文件"));

        checkpoint.receipts.insert(FROZEN.into(), json!({
            "input_revision":state.binding.input_revision,"directory":location
        }));
        let task = serde_json::from_value(json!({"id":"T-1","depends_on":[]})).unwrap();
        let error = verify_delivery(&project.0, &state, &checkpoint, &task).unwrap_err();
        assert!(error.contains("冻结输入须为普通文件"));
    }

    #[test]
    fn legacy_numbered_freeze_keeps_its_original_design_section() {
        let project = super::super::project_pipeline::edge_tests::Project::new();
        let root = project.0.join("legacy-freeze");
        fs::create_dir_all(root.join("docs/requirements")).unwrap();
        let task = json!({"id":"build","criterion_ids":["main:1"]});
        let freeze = Freeze {
            version: 1,
            plan: json!({"numbered_requirements":true,
                "spec":{"requirements":[{"id":"R1","criterion_id":"main:1"}]},
                "assignments":[{"contract":task}]}),
            baselines: BTreeMap::new(),
        };
        let mut design = String::new();
        let assignments = numbered_materials(&root, &freeze, &mut design).unwrap();
        assert_eq!(assignments["build"]["requirement_numbers"], json!(["T-1"]));
        assert_eq!(design, format!("\n## T-1 详设\n\n````json\n{}\n````\n",
            serde_json::to_string_pretty(&json!([task])).unwrap()));
    }
}
