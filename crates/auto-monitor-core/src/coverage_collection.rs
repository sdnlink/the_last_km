//! Operator-configured coverage tools and their immutable collector identity.
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Component, Path, PathBuf},
};

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LlvmCollector {
    pub profdata: PathBuf,
    pub cov: PathBuf,
    /// Instrumented executables relative to AUTO_MONITOR_EXECUTION_ROOT.
    pub binaries: Vec<String>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeCollector {
    pub node: PathBuf,
    pub test_files: Vec<String>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrowserCollector {
    pub browser: PathBuf,
    pub node: PathBuf,
    pub driver: PathBuf,
    pub test_files: Vec<String>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PythonCollector {
    pub python: PathBuf,
    pub coverage_wheel: PathBuf,
    pub test_files: Vec<String>,
    #[serde(default, skip_serializing_if = "is_disabled")]
    pub subprocess: bool,
}

fn is_disabled(value: &bool) -> bool {
    !value
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Collector {
    Llvm(LlvmCollector),
    Node(NodeCollector),
    Python(PythonCollector),
    Browser(BrowserCollector),
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct FrozenCollector {
    pub(crate) configuration: Collector,
    pub(crate) tools: BTreeMap<PathBuf, String>,
}

impl Collector {
    pub(crate) fn test_files(&self) -> &[String] {
        match self {
            Self::Llvm(_) => &[],
            Self::Node(node) => &node.test_files,
            Self::Python(python) => &python.test_files,
            Self::Browser(browser) => &browser.test_files,
        }
    }

    // AM-CONTRACT NCC-01: 固定采集器工具路径与摘要，使用仓库或执行目录内的相对输入路径。
    pub(crate) fn freeze(&self) -> Result<FrozenCollector, String> {
        let mut configuration = self.clone();
        let (paths, programs, limit, input) = match &mut configuration {
            Self::Llvm(llvm) => (
                &llvm.binaries,
                vec![&mut llvm.profdata, &mut llvm.cov],
                20,
                "LLVM 覆盖率采集须列出 1–20 个执行目录内的相对二进制路径",
            ),
            Self::Node(node) => (
                &node.test_files,
                vec![&mut node.node],
                80,
                "Node 覆盖率采集须列出 1–80 个仓库内的相对测试文件路径",
            ),
            Self::Python(python) => (
                &python.test_files,
                vec![&mut python.python, &mut python.coverage_wheel],
                80,
                "Python 覆盖率采集须列出 1–80 个仓库内的相对测试文件路径",
            ),
            Self::Browser(browser) => (
                &browser.test_files,
                vec![&mut browser.browser, &mut browser.node, &mut browser.driver],
                80,
                "浏览器覆盖率采集须列出 1–80 个仓库内的相对测试文件路径",
            ),
        };
        if paths.is_empty()
            || paths.len() > limit
            || paths.iter().any(|path| {
                path.contains('\0')
                    || Path::new(path).as_os_str().is_empty()
                    || Path::new(path)
                        .components()
                        .any(|part| !matches!(part, Component::Normal(_)))
            })
        {
            return Err(input.into());
        }
        let mut tools = BTreeMap::new();
        for path in programs {
            if !path.is_absolute() || !path.is_file() {
                return Err("覆盖率采集工具须为已批准的本机可执行文件绝对路径".into());
            }
            *path = path.canonicalize().map_err(|e| e.to_string())?;
            tools.insert(path.clone(), crate::execution_evidence::file_hash(path)?);
        }
        Ok(FrozenCollector {
            configuration,
            tools,
        })
    }
}

impl FrozenCollector {
    // AM-CONTRACT NCC-02: 开始和结束采集时核对已冻结的工具摘要。
    pub(crate) fn verify(&self) -> Result<(), String> {
        let programs = match &self.configuration {
            Collector::Llvm(llvm) => vec![&llvm.profdata, &llvm.cov],
            Collector::Node(node) => vec![&node.node],
            Collector::Python(python) => vec![&python.python, &python.coverage_wheel],
            Collector::Browser(browser) => vec![&browser.browser, &browser.node, &browser.driver],
        };
        if self.tools.len() != programs.len()
            || programs.into_iter().any(|path| {
                !self.tools.get(path).is_some_and(|expected| {
                    crate::execution_evidence::file_hash(path)
                        .is_ok_and(|actual| actual == *expected)
                })
            })
        {
            return Err("覆盖率采集工具与冻结版本不符".into());
        }
        Ok(())
    }
}
