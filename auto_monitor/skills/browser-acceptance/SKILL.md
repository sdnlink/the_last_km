---
name: browser-acceptance
description: Specify and review real browser checks for user-facing behavior in Auto Monitor.
---

# Verify the user-visible operation

- Use the actual entry point and the normal interaction sequence. Specify the starting state, action, and observable assertion. Prefer stable role or label selectors and wait for the expected state.
- For responsive behavior, exercise relevant viewport widths on both sides of the breakpoint. Separate what the user sees during a gesture from what is saved after release or restored after reload.
- Worker uses the project's browser tools to execute the requested operation, preparing a temporary browser profile in execution_root. Save actual output, screenshots and session references in execution_results; Reviewer inspects them and decides acceptance. If tools are unavailable, Worker first attempts preparation within existing authorization and reports the exact remaining external prerequisite.
- Reuse applicable cases and observations for the current candidate before collecting gaps. Reviewer sends a concrete operation and expected result through Watcher to Worker; no separate human executor registration is required for local browser work. Keep source read-only and profiles and exports writable in the execution directory. A local HTML prototype can use a scoped file:// entry. Preserve assignment, candidate, version, entry URL and session with the evidence. Legacy registered-case receipts remain historical evidence.

This workflow was informed by [Anthropic webapp-testing](https://github.com/anthropics/skills/tree/main/skills/webapp-testing) and [OpenAI Playwright](https://github.com/openai/skills/tree/main/skills/.curated/playwright).
