//! Bounded, read-only discovery. Selection is reconstructed from files, never client commands.
use crate::execution::{run_with_limits, ExecutionOptions, ExecutionRequest, ExecutionTimeouts};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};

const MAX_FILE: u64 = 512 * 1024;
fn code() -> String {
    "code".into()
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScanRequest {
    pub cwd: PathBuf,
    #[serde(default = "code")]
    pub task_type: String,
    #[serde(default)]
    pub python: String,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    pub signature: String,
    pub selected_ids: Vec<String>,
    #[serde(default)]
    pub python: String,
    #[serde(default = "code")]
    pub task_type: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Check {
    pub id: String,
    pub title: String,
    pub purpose: String,
    pub command: String,
    pub argv: Vec<String>,
    pub dependencies: Vec<String>,
    pub sources: Vec<String>,
    pub effects: String,
    pub recommended: bool,
}
#[derive(Debug, Serialize)]
pub struct Scan {
    pub cwd: PathBuf,
    pub task_type: String,
    pub python: String,
    pub signature: String,
    pub checks: Vec<Check>,
    pub ci_sources: Vec<String>,
    pub warnings: Vec<String>,
    pub truncated: bool,
    pub executed: bool,
    pub command_shell: String,
    #[serde(skip)]
    source_hashes: BTreeMap<String, String>,
}

struct Reader {
    root: PathBuf,
    hashes: BTreeMap<String, String>,
    warnings: Vec<String>,
    truncated: bool,
}
impl Reader {
    fn source(&mut self, name: &str) -> Option<Vec<u8>> {
        let path = self.root.join(name);
        let metadata = fs::symlink_metadata(&path).ok()?;
        if !metadata.is_file() || metadata.len() > MAX_FILE {
            return None;
        }
        let canonical = path.canonicalize().ok()?;
        if !canonical.starts_with(&self.root) {
            return None;
        }
        let mut bytes = Vec::new();
        fs::File::open(path)
            .ok()?
            .take(MAX_FILE + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() as u64 > MAX_FILE {
            return None;
        }
        self.hashes
            .insert(name.into(), crate::execution_evidence::digest(&bytes));
        Some(bytes)
    }
    fn text(&mut self, name: &str) -> Option<String> {
        self.source(name)
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
    }
    fn entries(&mut self, directory: &Path) -> Vec<fs::DirEntry> {
        let Ok(entries) = fs::read_dir(directory) else {
            self.warnings
                .push(format!("无法读取目录：{}", directory.display()));
            return vec![];
        };
        let mut entries: Vec<_> = entries.take(1001).filter_map(Result::ok).collect();
        if entries.len() > 1000 {
            self.truncated = true;
            entries.truncate(1000);
        }
        entries.sort_by_key(|entry| entry.file_name());
        entries
    }
}

/// Discover entries without executing manifests, test files, lifecycle hooks or a shell.
pub fn scan(request: &ScanRequest) -> Result<Scan, String> {
    if !request.cwd.is_absolute()
        || !request.cwd.is_dir()
        || !["code", "documentation", "service", "deployment", "other"]
            .contains(&request.task_type.as_str())
    {
        return Err("请填写现有项目的绝对路径和有效交付类型".into());
    }
    if request.python.len() > 4000
        || request.python.chars().any(char::is_control)
        || (!request.python.is_empty() && !Path::new(&request.python).is_absolute())
    {
        return Err("Python 解释器须为空或使用绝对路径".into());
    }
    if request.cwd.to_string_lossy().chars().any(char::is_control) {
        return Err("项目路径不能包含控制字符".into());
    }
    let root = request
        .cwd
        .canonicalize()
        .map_err(|e| format!("无法读取项目目录：{e}"))?;
    let mut reader = Reader {
        root: root.clone(),
        hashes: BTreeMap::new(),
        warnings: vec![],
        truncated: false,
    };
    let python = if !request.python.is_empty() {
        request.python.clone()
    } else {
        let venv = root.join(if cfg!(windows) {
            ".venv/Scripts/python.exe"
        } else {
            ".venv/bin/python"
        });
        if venv.is_file() {
            venv.to_string_lossy().into()
        } else {
            find_program("python3")
                .or_else(|| find_program("python"))
                .map(|p| p.to_string_lossy().into())
                .unwrap_or_else(|| venv.to_string_lossy().into())
        }
    };
    let (mut python_files, mut node_files, mut swift) = (Vec::new(), Vec::new(), Vec::new());
    let mut stack = vec![(root.clone(), 0)];
    let (mut directories, mut files) = (0, 0);
    while let Some((directory, depth)) = stack.pop() {
        directories += 1;
        if directories > 500 {
            reader.truncated = true;
            break;
        }
        let mut children = Vec::new();
        for entry in reader.entries(&directory) {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.chars().any(char::is_control) {
                continue;
            }
            if kind.is_dir()
                && depth < 4
                && !name.starts_with('.')
                && ![
                    "node_modules",
                    "target",
                    "build",
                    "dist",
                    "site-packages",
                    "__pycache__",
                ]
                .contains(&name.as_str())
            {
                children.push((entry.path(), depth + 1));
            } else if kind.is_file() {
                files += 1;
                if files > 10000 {
                    reader.truncated = true;
                    break;
                }
                let relative = entry
                    .path()
                    .strip_prefix(&root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                if name.ends_with(".py")
                    && (name.starts_with("test_") || name.ends_with("_test.py"))
                {
                    if python_files.len() < 80 && reader.source(&relative).is_some() {
                        python_files.push(relative);
                    } else if python_files.len() >= 80 {
                        reader.truncated = true;
                    }
                } else if node_test(&name) {
                    if node_files.len() < 80 && reader.source(&relative).is_some() {
                        node_files.push(relative);
                    } else if node_files.len() >= 80 {
                        reader.truncated = true;
                    }
                } else if name == "Package.swift" {
                    if swift.len() < 20 && reader.source(&relative).is_some() {
                        swift.push(relative);
                    } else if swift.len() >= 20 {
                        reader.truncated = true;
                    }
                }
            }
        }
        if files > 10000 {
            break;
        }
        stack.extend(children.into_iter().rev());
    }
    python_files.sort();
    node_files.sort();
    swift.sort();
    let mut checks = Vec::new();
    let mut add = |id: &str,
                   title: &str,
                   purpose: &str,
                   argv: Vec<String>,
                   dependencies: Vec<String>,
                   sources: Vec<String>,
                   effects: &str,
                   recommended: bool| {
        checks.push(Check {
            id: id.into(),
            title: title.into(),
            purpose: purpose.into(),
            command: shell_join(&argv),
            argv,
            dependencies,
            sources,
            effects: effects.into(),
            recommended,
        });
    };
    let python_text = python_files
        .iter()
        .filter_map(|path| reader.text(path))
        .collect::<Vec<_>>()
        .join("\n");
    let python_config = [
        "pyproject.toml",
        "pytest.ini",
        "setup.cfg",
        "requirements.txt",
        "requirements-dev.txt",
    ]
    .iter()
    .filter_map(|path| reader.text(path))
    .collect::<Vec<_>>()
    .join("\n");
    let unittest = python_files.iter().any(|path| {
        path.starts_with("tests/")
            && reader
                .text(path)
                .is_some_and(|text| text.contains("unittest"))
    });
    if unittest {
        add(
            "python-unittest",
            "Python 自动化测试",
            "运行已有 unittest 测试",
            vec![
                python.clone(),
                "-m".into(),
                "unittest".into(),
                "discover".into(),
                "-s".into(),
                "tests".into(),
                "-q".into(),
            ],
            vec![],
            python_files.clone(),
            "执行项目测试代码，可能生成缓存或访问外部服务",
            true,
        );
    }
    if !python_files.is_empty()
        && (python_config.contains("pytest")
            || python_text.contains("pytest")
            || python_text
                .lines()
                .any(|line| line.starts_with("def test_")))
    {
        add(
            "python-pytest",
            "Python pytest 测试",
            "运行已有 pytest 测试",
            vec![python.clone(), "-m".into(), "pytest".into(), "-q".into()],
            vec!["pytest".into()],
            python_files,
            "执行项目测试代码和测试插件",
            !unittest,
        );
    }
    if !node_files.is_empty() {
        add(
            "node-test",
            "Node 内置自动化测试",
            "验证已发现测试的行为与回归断言",
            [
                vec![
                    find_program("node")
                        .map(|path| path.to_string_lossy().into())
                        .unwrap_or_else(|| "node".into()),
                    "--test".into(),
                ],
                node_files.clone(),
            ]
            .concat(),
            vec![],
            node_files,
            "执行列出的测试代码；不安装依赖、不运行 npm 生命周期",
            true,
        );
    }
    if reader.source("scripts/check_docs.py").is_some() {
        add(
            "check_docs.py",
            "文档结构与链接",
            "检查已有文档登记、链接与引用",
            vec![python.clone(), "scripts/check_docs.py".into()],
            vec![],
            vec!["scripts/check_docs.py".into()],
            "执行项目已有检查脚本",
            request.task_type == "documentation",
        );
    }
    if let Some(package) = reader.text("package.json") {
        match serde_json::from_str::<Value>(&package) {
            Ok(Value::Object(package)) => {
                for (name, title) in [
                    ("test", "JavaScript 自动化测试"),
                    ("lint", "代码规范检查"),
                    ("typecheck", "类型检查"),
                    ("build", "构建检查"),
                ] {
                    if package
                        .get("scripts")
                        .and_then(|scripts| scripts[name].as_str())
                        .is_some_and(|script| !script.trim().is_empty())
                    {
                        add(
                            &format!("npm-{name}"),
                            title,
                            "执行 package.json 中已声明的脚本",
                            vec!["npm".into(), "run".into(), name.into()],
                            vec![],
                            vec!["package.json".into()],
                            "可能执行 pre/post 生命周期、写入产物或访问网络；不会安装依赖",
                            false,
                        );
                    }
                }
            }
            _ => reader
                .warnings
                .push("package.json 格式无效，未推荐其中的脚本".into()),
        }
    }
    for (manifest, id, title, argv, effects) in [
        (
            "Cargo.toml",
            "cargo-test",
            "Rust 自动化测试",
            vec!["cargo", "test", "--workspace"],
            "可能下载依赖、执行 build.rs 并写入编译缓存",
        ),
        (
            "go.mod",
            "go-test",
            "Go 自动化测试",
            vec!["go", "test", "./..."],
            "可能下载模块并执行集成测试",
        ),
    ] {
        if reader
            .text(manifest)
            .is_some_and(|text| !text.trim().is_empty())
        {
            add(
                id,
                title,
                "编译并运行项目已有测试",
                argv.into_iter().map(Into::into).collect(),
                vec![],
                vec![manifest.into()],
                effects,
                false,
            );
        }
    }
    for (index, manifest) in swift.iter().enumerate() {
        let directory = Path::new(manifest)
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
            .to_string_lossy()
            .replace('\\', "/");
        add(
            &format!("swift-test-{}", index + 1),
            &format!("Swift 包测试：{directory}"),
            "测试 Swift Package；不代表 Apple 应用完整验收",
            vec![
                "swift".into(),
                "test".into(),
                "--package-path".into(),
                directory,
            ],
            vec![],
            vec![manifest.clone()],
            "可能下载包并生成 .build；Apple 框架需要对应 SDK",
            false,
        );
    }
    let mut ci_sources = Vec::new();
    let workflows = root.join(".github/workflows");
    if workflows
        .canonicalize()
        .is_ok_and(|path| path.starts_with(&root))
    {
        for entry in reader.entries(&workflows).into_iter().take(20) {
            if entry
                .path()
                .extension()
                .is_some_and(|ext| ext == "yml" || ext == "yaml")
            {
                let name = format!(".github/workflows/{}", entry.file_name().to_string_lossy());
                if reader.source(&name).is_some() {
                    ci_sources.push(name);
                }
            }
        }
    }
    if root.join(".git").exists() {
        add(
            "git-diff",
            "改动格式检查",
            "检查空白错误；不能证明业务功能可用",
            vec!["git".into(), "diff".into(), "--check".into()],
            vec![],
            vec![],
            "只读本地 Git 改动",
            true,
        );
    }
    for check in &mut checks {
        if request.task_type == "deployment"
            || request.task_type == "documentation" && check.id != "check_docs.py"
        {
            check.recommended = false;
        }
    }
    if reader.truncated {
        reader
            .warnings
            .push("已达到扫描范围上限，结果只包含本次读取到的检查入口".into());
    }
    let signature = crate::execution_evidence::digest(json!({"cwd":root,"task_type":request.task_type,"python":python,"sources":reader.hashes,"checks":checks,"truncated":reader.truncated}).to_string().as_bytes());
    Ok(Scan {
        cwd: root,
        task_type: request.task_type.clone(),
        python,
        signature,
        checks,
        ci_sources,
        warnings: reader.warnings,
        truncated: reader.truncated,
        executed: false,
        command_shell: if cfg!(windows) { "powershell" } else { "posix" }.into(),
        source_hashes: reader.hashes,
    })
}

/// The selected entry must actually exist in the Git worktree given to Worker.
pub fn validate_workspace(
    found: &Scan,
    selected: &[Check],
    workspace: &Path,
) -> Result<(), String> {
    let mut reader = Reader {
        root: workspace.canonicalize().map_err(|e| e.to_string())?,
        hashes: BTreeMap::new(),
        warnings: vec![],
        truncated: false,
    };
    for source in selected
        .iter()
        .flat_map(|check| check.sources.iter())
        .collect::<BTreeSet<_>>()
    {
        if reader.source(source).is_none()
            || reader.hashes.get(source) != found.source_hashes.get(source)
        {
            return Err(format!("所选检查文件未进入任务工作副本：{source}。请先提交检查入口后重新扫描，或清除扫描选择"));
        }
    }
    Ok(())
}

fn node_test(name: &str) -> bool {
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return false;
    };
    ["js", "cjs", "mjs"].contains(&ext)
        && (stem == "test"
            || ["_", "-", "."].iter().any(|separator| {
                stem.starts_with(&format!("test{separator}"))
                    || stem.ends_with(&format!("{separator}test"))
            }))
}
fn shell_join(argv: &[String]) -> String {
    let command = argv
        .iter()
        .map(|arg| {
            #[cfg(not(windows))]
            {
                shlex::try_quote(arg)
                    .expect("generated argument without NUL")
                    .into_owned()
            }
            #[cfg(windows)]
            {
                format!("'{}'", arg.replace('\'', "''"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    if cfg!(windows) {
        format!("& {command}")
    } else {
        command
    }
}
fn find_program(name: &str) -> Option<PathBuf> {
    let direct = Path::new(name);
    if direct.is_absolute() {
        return executable(direct).then(|| direct.to_path_buf());
    }
    env::split_paths(&env::var_os("PATH")?)
        .filter(|path| path.is_absolute())
        .find_map(|dir| {
            let candidates = if cfg!(windows) {
                vec![
                    dir.join(format!("{name}.exe")),
                    dir.join(format!("{name}.cmd")),
                    dir.join(name),
                ]
            } else {
                vec![dir.join(name)]
            };
            candidates.into_iter().find(|path| executable(path))
        })
}
fn executable(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .is_ok_and(|metadata| metadata.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

pub fn select(request: &ScanRequest, selection: &Selection) -> Result<(Scan, Vec<Check>), String> {
    if selection.selected_ids.len() > 40
        || selection.selected_ids.iter().collect::<BTreeSet<_>>().len()
            != selection.selected_ids.len()
    {
        return Err("检查选择须为最多 40 个不同编号".into());
    }
    if selection.task_type != request.task_type {
        return Err("交付类型已变化，请重新扫描".into());
    }
    let found = scan(&ScanRequest {
        python: selection.python.clone(),
        ..request.clone()
    })?;
    if found.signature != selection.signature {
        return Err("项目检查入口或解释器已变化，请重新扫描并确认检查项".into());
    }
    let selected = selection
        .selected_ids
        .iter()
        .map(|id| {
            found
                .checks
                .iter()
                .find(|check| &check.id == id)
                .cloned()
                .ok_or_else(|| "所选检查入口不存在，请重新扫描".into())
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok((found, selected))
}

/// Probe prerequisites only. Missing dependencies are observations for Worker, not acceptance.
pub fn preflight(request: &ScanRequest, selection: &Selection) -> Result<Value, String> {
    let (found, selected) = select(request, selection)?;
    let mut rows = Vec::new();
    let mut python_probe = None;
    for check in &selected {
        let program = find_program(&check.argv[0]);
        let mut errors = Vec::new();
        let mut observations = Vec::new();
        if program.is_none() {
            errors.push(format!("找不到可执行程序：{}", check.argv[0]));
        }
        if check.argv[0] == found.python && program.is_some() {
            if python_probe.is_none() {
                let result = run_with_limits(&ExecutionRequest {
                    program: program.clone().unwrap(), args: vec!["-I".into(), "-c".into(), "import sys,importlib.util,json;print(json.dumps({'version':list(sys.version_info[:2]),'pytest':importlib.util.find_spec('pytest') is not None}))".into()],
                    cwd: env::temp_dir(), environment: vec![],
                }, ExecutionOptions::from(ExecutionTimeouts { turn_timeout: Duration::from_secs(5), idle_timeout: Duration::from_secs(5) }).with_output_limit(64 * 1024), |_| {});
                python_probe = Some(
                    result
                        .ok()
                        .filter(|result| result.status.success() && result.interruption.is_none())
                        .and_then(|result| serde_json::from_slice::<Value>(&result.stdout).ok())
                        .unwrap_or(Value::Null),
                );
            }
            let probe = python_probe.as_ref().unwrap();
            match probe["version"]
                .as_array()
                .filter(|v| v.len() == 2)
                .and_then(|v| Some((v[0].as_u64()?, v[1].as_u64()?)))
            {
                None => errors.push("解释器无法完成环境检查或已超时".into()),
                Some(version) if version < (3, 11) => {
                    errors.push("需要 Python 3.11 或更高版本".into())
                }
                _ => {}
            }
            if check.dependencies.iter().any(|module| module == "pytest") && probe["pytest"] != true
            {
                errors.push("缺少依赖：pytest".into());
            }
        }
        if check.id.starts_with("npm-") {
            let mut reader = Reader {
                root: found.cwd.clone(),
                hashes: BTreeMap::new(),
                warnings: vec![],
                truncated: false,
            };
            if let Some(bytes) = reader.source("package.json") {
                if let Ok(package) = serde_json::from_slice::<Value>(&bytes) {
                    if ["dependencies", "devDependencies"].iter().any(|field| {
                        package[field]
                            .as_object()
                            .is_some_and(|items| !items.is_empty())
                    }) && !found.cwd.join("node_modules").is_dir()
                    {
                        errors
                            .push("项目声明了依赖但没有 node_modules，需由 Worker 准备环境".into());
                    }
                }
            }
        }
        if ["cargo-test", "go-test"].contains(&check.id.as_str()) {
            observations.push("未编译或下载依赖，工具存在不代表构建环境与依赖已齐备");
        }
        rows.push(json!({"id":check.id,"title":check.title,"status":if errors.is_empty(){"ready"}else{"environment_unavailable"},"executable":program,"errors":errors,"observations":observations}));
    }
    Ok(
        json!({"ready":rows.iter().all(|row|row["status"]=="ready"),"checks":rows,"executed":false,"signature":found.signature}),
    )
}
