//! Design tasks use the normal worktree and approval protocol, with a restricted artifact scope.
use super::*;
use quick_xml::{
    events::{BytesStart, Event},
    Reader,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
};

pub(super) const CONCEPT: &str = "concept";
pub(super) const DELIVERY: &str = "design-delivery";
pub(super) const SELECTION: &str = "/design/selection";
pub(super) const REQUIRED: &str = "/design/required";
pub(super) const CHECK: &str = "design:artifacts";
pub(super) const PROJECT_REVIEW: &str = "/design/project-review";
pub(super) const MILESTONE_REVIEW: &str = "/design/milestone-review";

pub(super) fn uses_milestone_review(checkpoint: &RunCheckpoint) -> bool {
    checkpoint.receipts.get(MILESTONE_REVIEW) == Some(&Value::Bool(true))
}

pub(super) fn automatic_check(checkpoint: &RunCheckpoint) -> Result<Option<&Value>, String> {
    if checkpoint.phase != RunPhase::Review || !uses_milestone_review(checkpoint) {
        return Ok(None);
    }
    let Some(task) = checkpoint.next_pending() else {
        return Ok(None);
    };
    let interim = match task.contract.get("delivery_scope").and_then(Value::as_str) {
        Some("function") => true,
        Some("module") => task.contract.get("module_id").and_then(Value::as_str) == Some(DELIVERY),
        _ => false,
    };
    if !interim || !crate::workflow_contract::verified(checkpoint)
        || crate::workflow_contract::has_blocking_issues(checkpoint)?
    {
        return Ok(None);
    }
    Ok(checkpoint.receipts.get(crate::workflow_contract::GATE).filter(|gate| {
        gate["checks"].as_array().is_some_and(|checks| {
            checks.iter().any(|check| check["check_id"] == CHECK && check["passed"] == true)
        })
    }))
}
pub(super) const INSTRUCTIONS: &str = "界面设计任务。Worker 在本任务中担任界面设计角色。先只读理解项目结构、技术栈和已有界面，列出尚缺的用户、场景、设备与风格信息，一次提出。Reviewer 在 plan 的 summary 写明现有结构、技术栈与界面理解，requests 列出需要用户补充的信息。规划说明信息架构、候选页面和取舍，待用户确认计划后开始图纸。只在 design/ 交付 Markdown、Mermaid、静态 SVG 或 PNG。禁止编写业务或前端实现、HTML/CSS/JS、测试脚本和构建配置。Reviewer 使用同一候选实读交付，不执行项目业务脚本。\nconcept 模块交付 design/信息架构与页面清单.md、design/用户流程.mmd（也可用 .svg）、design/方案对比.md。每页两至三个可选择方案，在 design/<模块>/<页面>/方案A/线框/<模块>-<页面>-v1.svg 等位置保存独立线框。选项从方案A、方案B、方案C 中取用，按方案比较信息密度、可访问性及一致性。模块验收前由用户选择方案。\ndesign-delivery 依赖 concept 模块签收；按 design_selection 中的用户选择，在对应方案的 视觉/ 目录交付同名 SVG 或 PNG。每页提供 design/<模块>/<页面>/交互说明.md，写明默认、悬停、焦点、禁用、加载、空态和错误态。最后交付 design/设计规范.md（配色、字体、间距和 Design Tokens）及 design/组件清单.md。Reviewer 核对高保真和交互规范后由用户签收。\n规划内两个模块各包含可写设计派单及独立只读验收派单。edit_files 精确列出备选图纸路径，高保真派单预先列出各候选方案的可选输出路径，实施时只写被选中的方案。最终只读核对涵盖两个模块。spec 和派单的 check_ids 统一使用内置 design:artifacts。保留实际文件、候选和报告引用。";
const MAX_ARTIFACT: u64 = 8 * 1024 * 1024;

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Brief {
    pub audience: String,
    pub scenarios: String,
    pub devices: String,
    pub brand: String,
}

pub(crate) fn configure(config: &mut AgentTask) {
    if config.task_type != "design" {
        return;
    }
    config.managed_plan = true;
    config.auto_merge = true;
    config.design_brief.get_or_insert_with(Brief::default);
    config.manual_module_acceptance = vec![CONCEPT.into(), DELIVERY.into()];
    config.modules = vec![
        json!({"id":CONCEPT,"title":"信息架构与备选方案","acceptance":["核对现有项目，交付信息架构、用户流程、每页两至三个线框方案及其取舍"]}),
        json!({"id":DELIVERY,"title":"视觉稿与设计规范","depends_on":[CONCEPT],"acceptance":["按用户选定方案交付逐页视觉稿、交互说明、Design Tokens 与组件清单"]}),
    ];
}

pub(super) fn validate_task(config: &AgentTask) -> Result<(), String> {
    if config.task_type != "design" {
        return if config.design_brief.is_some() {
            Err("设计简述仅用于界面设计任务".into())
        } else {
            Ok(())
        };
    }
    if !cfg!(any(target_os = "linux", target_os = "macos")) {
        return Err("界面设计需要能够强制限制源码写入范围的角色隔离".into());
    }
    if !config.repositories.is_empty()
        || !config.checks.is_empty()
        || config.acceptance_plan.is_some()
        || !config.requirements.is_empty()
        || !config.coverage_collectors.is_empty()
    {
        return Err("界面设计使用单个项目与内置图纸验收，无需附加仓库或业务检查".into());
    }
    if config.design_brief.as_ref().is_some_and(|brief| {
        [
            &brief.audience,
            &brief.scenarios,
            &brief.devices,
            &brief.brand,
        ]
        .into_iter()
        .any(|field| field.len() > 8000 || field.contains('\0'))
    }) {
        return Err("每项设计简述不得超过 8 KiB 或含有 NUL".into());
    }
    if [&config.worker, &config.reviewer]
        .into_iter()
        .chain(config.referee.iter())
        .any(|role| role.provider == "paseo")
    {
        return Err(
            "界面设计须使用 Auto Monitor 能直接隔离的执行器，当前 Paseo daemon 不提供此写入边界"
                .into(),
        );
    }
    Ok(())
}

pub(super) fn writable_directory(workspace: &Path) -> Result<PathBuf, String> {
    let path = workspace.join("design");
    match fs::symlink_metadata(&path) {
        Ok(info) if info.is_dir() && !info.file_type().is_symlink() => {}
        Ok(_) => return Err("设计目录须为工作副本内的普通目录".into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir(&path).map_err(err)?
        }
        Err(error) => return Err(err(error)),
    }
    Ok(path)
}

fn extension(path: &str) -> Result<&str, String> {
    if !path.starts_with("design/")
        || path.contains(['\\', ':', '\0', '\n', '\r'])
        || path
            .split('/')
            .any(|part| matches!(part, "" | "." | ".." | ".git"))
    {
        return Err(format!("界面设计只能在 design/ 内使用普通图纸路径：{path}"));
    }
    match Path::new(path).extension().and_then(|ext| ext.to_str()) {
        Some(ext @ ("md" | "mmd" | "svg" | "png")) => Ok(ext),
        _ => Err(format!("图纸只接受 Markdown、Mermaid、SVG 和 PNG：{path}")),
    }
}

fn svg_element(element: &BytesStart<'_>) -> Result<(), String> {
    let name = element.local_name();
    if matches!(
        name.as_ref(),
        "script" | "style" | "foreignObject" | "animate" | "set" | "iframe"
    ) {
        return Err("SVG 图纸不得嵌入脚本、样式表、外部页面或动态行为".into());
    }
    for attribute in element.attributes() {
        let attribute = attribute.map_err(err)?;
        let name = attribute.key.local_name();
        let value = attribute
            .normalized_value(quick_xml::XmlVersion::Implicit1_0)
            .map_err(err)?;
        let key = name.as_ref();
        let lower = value.to_ascii_lowercase();
        if key.starts_with("on")
            || matches!(key, "style" | "src" | "base")
            || (key == "href" && !value.starts_with('#'))
            || lower.contains("javascript:")
            || (lower.contains("url(") && !lower.starts_with("url(#"))
        {
            return Err("SVG 图纸只能使用本地引用与静态图形属性".into());
        }
    }
    Ok(())
}

fn validate_file(path: &str, bytes: &[u8]) -> Result<(), String> {
    match extension(path)? {
        "png" => {
            if bytes.len() < 33 || !bytes.starts_with(b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR") {
                return Err("PNG 文件缺少有效图像头".into());
            }
        }
        "svg" => {
            std::str::from_utf8(bytes).map_err(err)?;
            let mut reader = Reader::from_reader(bytes);
            let mut root = false;
            let mut depth = 0usize;
            loop {
                let event = reader.read_event().map_err(err)?;
                match &event {
                    Event::Start(element) | Event::Empty(element) => {
                        if depth == 0 {
                            if root || element.local_name().as_ref() != "svg" {
                                return Err("图纸须有唯一的 SVG 根元素".into());
                            }
                            root = true;
                        }
                        svg_element(element)?;
                        if matches!(event, Event::Start(_)) {
                            depth += 1;
                        }
                    }
                    Event::End(_) if depth > 0 => depth -= 1,
                    Event::DocType(_) | Event::PI(_) => {
                        return Err("SVG 图纸不得包含文档类型或处理指令".into())
                    }
                    Event::Eof if root && depth == 0 => break,
                    Event::Eof => return Err("SVG 图纸未完整闭合".into()),
                    _ => {}
                }
            }
        }
        _ => {
            let text = std::str::from_utf8(bytes).map_err(err)?;
            if text.trim().is_empty() || text.contains('\0') {
                return Err("设计说明或流程图不能为空".into());
            }
            for line in text.lines() {
                let line = line.trim_start().to_ascii_lowercase();
                if let Some(language) = line
                    .strip_prefix("```")
                    .or_else(|| line.strip_prefix("~~~"))
                {
                    if [
                        "html",
                        "css",
                        "js",
                        "jscript",
                        "javascript",
                        "jsx",
                        "tsx",
                        "typescript",
                        "vue",
                        "svelte",
                    ]
                    .contains(&language.trim())
                    {
                        return Err("设计说明不得包含前端实现代码".into());
                    }
                }
                if ["<script", "<style", "<iframe", "<!doctype html"]
                    .iter()
                    .any(|tag| line.contains(tag))
                {
                    return Err("设计说明不得嵌入网页代码".into());
                }
            }
        }
    }
    Ok(())
}

fn read_file(workspace: &Path, path: &str) -> Result<Vec<u8>, String> {
    extension(path)?;
    let target = workspace.join(path);
    if target
        .ancestors()
        .take_while(|ancestor| *ancestor != workspace)
        .any(Path::is_symlink)
    {
        return Err(format!("图纸路径不能包含符号链接：{path}"));
    }
    let metadata = fs::symlink_metadata(&target).map_err(err)?;
    if !metadata.is_file() || metadata.len() > MAX_ARTIFACT {
        return Err(format!("图纸须为不超过 8 MiB 的普通文件：{path}"));
    }
    let mut bytes = Vec::new();
    fs::File::open(target)
        .map_err(err)?
        .take(MAX_ARTIFACT + 1)
        .read_to_end(&mut bytes)
        .map_err(err)?;
    if bytes.len() as u64 > MAX_ARTIFACT {
        return Err(format!("图纸超过 8 MiB：{path}"));
    }
    validate_file(path, &bytes).map_err(|error| format!("{path}：{error}"))?;
    Ok(bytes)
}

pub(super) fn validate_changes(workspace: &Path, files: &[String]) -> Result<(), String> {
    for path in files {
        extension(path)?;
        match fs::symlink_metadata(workspace.join(path)) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            _ => {
                read_file(workspace, path)?;
            }
        }
    }
    Ok(())
}

fn artifact_paths(workspace: &Path, tree: &str) -> Result<Vec<String>, String> {
    let entries = git_output(workspace, &["ls-tree", "-r", "-z", tree, "--", "design/"])?;
    let files = entries
        .split_terminator('\0')
        .filter_map(|entry| {
            let (header, path) = entry.split_once('\t')?;
            (header.starts_with("100644 blob ") && extension(path).is_ok()).then(|| path.to_owned())
        })
        .collect();
    Ok(files)
}

pub(super) fn evidence(
    workspace: &Path,
    tree: &str,
    module: &str,
    selected: Option<&str>,
) -> Result<Value, String> {
    let paths = artifact_paths(workspace, tree)?;
    let has = |path: &str| paths.iter().any(|file| file == path);
    if !has("design/信息架构与页面清单.md")
        || !has("design/方案对比.md")
        || !(has("design/用户流程.mmd") || has("design/用户流程.svg"))
    {
        return Err("缺少信息架构与页面清单、用户流程或方案对比".into());
    }
    let mut layouts: BTreeMap<(&str, &str), BTreeSet<&str>> = BTreeMap::new();
    let mut visual = BTreeSet::new();
    for path in &paths {
        let segments: Vec<_> = path.split('/').collect();
        let ["design", group, page, choice @ ("方案A" | "方案B" | "方案C"), fidelity, name] =
            &segments[..]
        else {
            continue;
        };
        let valid_name = name
            .strip_prefix(&format!("{group}-{page}-v"))
            .and_then(|version| version.rsplit_once('.'))
            .is_some_and(|(version, ext)| {
                !version.is_empty()
                    && version.bytes().all(|ch| ch.is_ascii_digit() || ch == b'.')
                    && matches!(ext, "svg" | "png")
            });
        if !valid_name {
            continue;
        }
        match *fidelity {
            "线框" if name.ends_with(".svg") => {
                layouts.entry((group, page)).or_default().insert(choice);
            }
            "视觉" if Some(*choice) == selected => {
                visual.insert((*group, *page));
            }
            _ => {}
        }
    }
    if layouts.is_empty()
        || layouts
            .values()
            .any(|options| !options.contains("方案A") || !options.contains("方案B"))
    {
        return Err("每个设计页面须有方案A和方案B的独立 SVG 线框图".into());
    }
    let mut options = vec!["方案A", "方案B"];
    if layouts.values().all(|options| options.contains("方案C")) {
        options.push("方案C");
    }
    if module != CONCEPT {
        if selected.is_none_or(|choice| !options.contains(&choice)) {
            return Err("高保真交付缺少已确认的设计方案".into());
        }
        if !has("design/设计规范.md") || !has("design/组件清单.md") {
            return Err("缺少设计规范或组件清单".into());
        }
        for &(group, page) in layouts.keys() {
            if !visual.contains(&(group, page))
                || !has(&format!("design/{group}/{page}/交互说明.md"))
            {
                return Err(format!("{group}/{page} 缺少选定方案的视觉稿或交互说明"));
            }
        }
    }
    for path in &paths {
        read_file(workspace, path)?;
    }
    Ok(json!({"artifacts":paths,"options":options}))
}

pub(super) fn preview(
    state: &WorkflowState,
    checkpoint: &RunCheckpoint,
    payload: &Value,
) -> Result<Value, String> {
    if state.config.task_type != "design" {
        return Err("图纸预览只适用于界面设计任务".into());
    }
    let path = payload["path"].as_str().ok_or("缺少图纸路径")?;
    let kind = extension(path)?;
    let signoff = plan_approval::status(state, checkpoint, true);
    let tree =
        if signoff["status"] == "module_pending" && payload["revision"] == signoff["revision"] {
            signoff["signoff"]["tree"].as_str()
        } else {
            state
                .deliveries
                .iter()
                .rev()
                .find(|item| item["kind"] == "accepted" && item["tree"] == payload["revision"])
                .and_then(|item| item["tree"].as_str())
        }
        .ok_or("图纸候选已变化，请刷新设计任务")?;
    let repo = state.source_root();
    if !artifact_paths(repo, tree)?.iter().any(|file| file == path) {
        return Err("该候选没有这张图纸".into());
    }
    let object = format!("{tree}:{path}");
    let size = git(repo, &["cat-file", "-s", &object])?
        .parse::<u64>()
        .map_err(err)?;
    if size > MAX_ARTIFACT {
        return Err("图纸超过 8 MiB".into());
    }
    let output = crate::execution::background_command("git")
        .arg("-C")
        .arg(repo)
        .args(["cat-file", "blob", &object])
        .output()
        .map_err(err)?;
    if !output.status.success() || output.stdout.len() as u64 != size {
        return Err("无法读取已登记的图纸版本".into());
    }
    validate_file(path, &output.stdout)?;
    use base64::Engine as _;
    Ok(
        json!({"path":path,"format":kind,"base64":base64::engine::general_purpose::STANDARD.encode(output.stdout)}),
    )
}

pub(super) fn delivered(state: &WorkflowState) -> Result<Value, String> {
    if state.config.task_type != "design" {
        return Err("图纸列表只适用于界面设计任务".into());
    }
    let accepted = state.deliveries.iter().rev().find(|row| {
        row["kind"] == "accepted"
            && row["delivery_scope"] == "requirement"
            && row["available"] == true
    });
    let Some(tree) = accepted.and_then(|row| row["tree"].as_str()) else {
        return Ok(json!({"artifacts":[]}));
    };
    Ok(json!({"revision":tree,"artifacts":artifact_paths(state.source_root(), tree)?}))
}
