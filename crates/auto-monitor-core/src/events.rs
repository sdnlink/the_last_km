//! Task and module association for lossless live process output.
use crate::execution::{
    run_command_streaming, ExecutionError, ExecutionRequest, ExecutionResult, OutputStream,
};

/// Raw output associated with caller-supplied identifiers.
/// Chunk boundaries and ordering between streams are unspecified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskOutputEvent {
    pub task_id: String,
    pub module_id: String,
    pub stream: OutputStream,
    pub bytes: Vec<u8>,
}

/// Execute and forward output on the calling thread, preserving each stream's
/// byte order. The callback should return promptly. Identifiers are copied
/// verbatim; this function neither advances task state nor interprets output.
pub fn run_task_streaming(
    task_id: &str,
    module_id: &str,
    request: &ExecutionRequest,
    mut on_output: impl FnMut(TaskOutputEvent),
) -> Result<ExecutionResult, ExecutionError> {
    run_command_streaming(request, |event| {
        on_output(TaskOutputEvent {
            task_id: task_id.to_owned(),
            module_id: module_id.to_owned(),
            stream: event.stream,
            bytes: event.bytes,
        });
    })
}
