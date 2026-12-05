use serde::{Deserialize, Serialize};
use std::time::SystemTime;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum RunStatus {
    Pending,
    Running,
    Pausing,
    Paused,
    Stopping,
    Stopped,
    Interrupted,
    Succeeded,
    Failed,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum ModuleStatus {
    Pending,
    Running,
    Pausing,
    Paused,
    Stopping,
    Stopped,
    Interrupted,
    Succeeded,
    Failed,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Module {
    pub id: String,
    pub name: String,
    pub status: ModuleStatus,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub name: String,
    pub status: RunStatus,
    pub modules: Vec<Module>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LogEvent {
    pub task_id: String,
    pub module_id: String,
    pub message: String,
    pub timestamp: SystemTime,
}

impl LogEvent {
    pub fn new(
        task_id: impl Into<String>,
        module_id: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            task_id: task_id.into(),
            module_id: module_id.into(),
            message: message.into(),
            timestamp: SystemTime::now(),
        }
    }
}
