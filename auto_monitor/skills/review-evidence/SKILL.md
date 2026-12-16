---
name: review-evidence
description: Review Auto Monitor candidates against Worker execution results and retained historical receipts and report precise evidence or remaining gaps.
---

# Review evidence from the current candidate

For code tasks, inspect the current `development_sequence` and separately accept each preparation artifact before the next stage. Verify that scaffold functions remain stubs or existing referenced functions, pseudocode covers all frozen function IDs and numbered requirements, and source contract comments match the reviewed function list. Nonempty artifact text is not semantic approval. Review the actual function behavior against every mapped criterion after implementation; do not accept comments or pseudocode as completed behavior. A changed input version or artifact requires renewed review.

1. Use the protocol pipeline. Inspect the current Worker's execution_results and original stdout/stderr or artifacts, matching candidate, round and assigned behavior. Inspect the coordinator's candidate-bound command receipts too: Python supplies controller_checks and native frozen workflows supply verification. A role's claim cannot replace a failed or missing required command receipt. Reviewer owns business acceptance and audit closure; return concrete repair, environment or evidence requests to Worker. Retained historical receipts may support the review when their candidate and operation still match; zero configured commands do not establish that all acceptance behavior was executed. See [command checks and recovery](../../../docs/protocol-pipeline.md#控制器独立检查).
2. Map each material claim to what the selected check actually observed. For browser behavior, distinguish source inspection from an executed interaction. An assertion about the final layout after release does not establish what the user saw while dragging. When a check omits the relevant operation, describe the missing observation and its expected result.
3. Return a focused gap with the entry point, input or action, and observed or inferred result. Use the actual recorded result for approval decisions. When only an evidence reference needs correction, retain the substantive conclusion and correct that reference.
4. Check local tools and already collected evidence before requesting field evidence. Name the missing operation, expected observation and executable entry point. Worker can prepare dependencies and collect temporary build, database or browser output in execution_root while source remains read-only. Do not ask Watcher to execute this work or require manual executor registration for ordinary local operations. Preserve valid observations and assess only actual remaining gaps.

This workflow was informed by [Superpowers verification-before-completion](https://github.com/obra/superpowers/tree/main/skills/verification-before-completion) and [Anthropic webapp-testing](https://github.com/anthropics/skills/tree/main/skills/webapp-testing).
