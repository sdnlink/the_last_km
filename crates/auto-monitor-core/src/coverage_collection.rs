//! Operator-configured LLVM tools and their immutable collector identity.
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

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct FrozenCollector {
    pub(crate) configuration: LlvmCollector,
    pub(crate) tools: BTreeMap<PathBuf, String>,
}

impl LlvmCollector {
    pub(crate) fn freeze(&self) -> Result<FrozenCollector, String> {
        if self.binaries.is_empty()
            || self.binaries.len() > 20
            || self.binaries.iter().any(|path| {
                let path = Path::new(path);
                path.is_absolute()
                    || path
                        .components()
                        .any(|part| !matches!(part, Component::Normal(_)))
                    || path.as_os_str().is_empty()
            })
        {
            return Err("LLVM 覆盖率采集须列出 1–20 个执行目录内的相对二进制路径".into());
        }
        let mut configuration = self.clone();
        let mut tools = BTreeMap::new();
        for path in [&mut configuration.profdata, &mut configuration.cov] {
            if !path.is_absolute() || !path.is_file() {
                return Err("LLVM 采集工具须为已批准的本机可执行文件绝对路径".into());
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
    pub(crate) fn verify(&self) -> Result<(), String> {
        if self.tools.len() != 2
            || [&self.configuration.profdata, &self.configuration.cov]
                .iter()
                .any(|path| {
                    !self.tools.get(*path).is_some_and(|expected| {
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
