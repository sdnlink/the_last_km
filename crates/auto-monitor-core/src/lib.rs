pub mod model;

pub use model::{LogEvent, Module, ModuleStatus, RunStatus, Task};
pub mod storage {
    include!("storage.rs");

    // Share the T8 replacement implementation with the run store.
    pub(crate) fn replace_run_file(source: &Path, destination: &Path) -> io::Result<()> {
        replace_snapshot(source, destination)
    }
}

pub mod run_checkpoint;
pub mod conveyor;
mod workflow_routes;

pub mod protocol;

mod diagnostic_redaction;
mod chat_output;
pub mod execution;
pub mod process_resources;

pub mod events;

pub mod planning;

pub mod supervisor;
mod workflow_contract;
pub mod development_sequence;
mod source_contracts;

pub mod recovery;

pub mod review_guard;

pub mod control;

pub mod module_ledger;

pub mod agent_installation;
pub mod codex_auth;
pub mod codex_configuration;
pub mod console_session;
pub mod provider_usage;
pub mod providers;

mod agent_skills;
mod agent_handoff;
pub mod agent_workflow;
mod artifact_archive;
pub mod attachments;
mod evolution_activation;
mod evolution_evidence;
mod evolution_promotion;
mod evolution_verification;
pub mod execution_evidence;
pub mod coverage_collection;
pub mod legacy_import;
pub mod managed_preview;
pub mod mcp;
pub mod native_activation;
pub mod deployment_approval;
pub mod history_evaluation;
pub mod native_cache;
pub mod native_evolution;
mod native_followup;
pub mod native_guardian;
pub mod native_isolation;
pub mod native_lifecycle;
pub mod native_preview;
mod native_project_history;
pub mod native_quota;
pub mod native_resources;
pub mod native_service_upgrade;
pub mod native_supervision;
mod native_wait;
pub mod paths;
pub mod project_checks;
mod project_directories;

pub mod native_doctor;

mod legacy_audit;

pub use console_session::retention as native_retention;
