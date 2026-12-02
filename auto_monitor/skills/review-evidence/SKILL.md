---
name: review-evidence
description: Review Auto Monitor candidates against Worker execution results and retained historical receipts and report precise evidence or remaining gaps.
---

# Review evidence from the current candidate

1. Use the protocol pipeline. Inspect the current Worker's execution_results and original stdout/stderr or artifacts, matching candidate, round and assigned behavior. Reviewer owns acceptance and audit closure; return concrete repair, environment or evidence requests to Worker. Watcher only checks message format and routes the result. Retained historical receipts may support the review when their candidate and operation still match; they do not activate the removed engine.
2. Map each material claim to what the selected check actually observed. For browser behavior, distinguish source inspection from an executed interaction. An assertion about the final layout after release does not establish what the user saw while dragging. When a check omits the relevant operation, describe the missing observation and its expected result.
3. Return a focused gap with the entry point, input or action, and observed or inferred result. Use the actual recorded result for approval decisions. When only an evidence reference needs correction, retain the substantive conclusion and correct that reference.
4. Check local tools and already collected evidence before requesting field evidence. Name the missing operation, expected observation and executable entry point. Worker can prepare dependencies and collect temporary build, database or browser output in execution_root while source remains read-only. Do not ask Watcher to execute this work or require manual executor registration for ordinary local operations. Preserve valid observations and assess only actual remaining gaps.

This workflow was informed by [Superpowers verification-before-completion](https://github.com/obra/superpowers/tree/main/skills/verification-before-completion) and [Anthropic webapp-testing](https://github.com/anthropics/skills/tree/main/skills/webapp-testing).
