---
name: browser-acceptance
description: Specify and review real browser checks for user-facing behavior in Auto Monitor.
---

# Verify the user-visible operation

- Use the actual entry point and the normal interaction sequence. Specify the starting state, action, and observable assertion. Prefer stable role or label selectors and wait for the expected state.
- For responsive behavior, exercise relevant viewport widths on both sides of the breakpoint. Separate what the user sees during a gesture from what is saved after release or restored after reload.
- Use Auto Monitor’s task **浏览器 → 启动预览** for interactive project checks when desktop controls are available. Its separate loopback server runs in the app, so static projects can be opened without starting a server or browser process from the Worker sandbox. Choose the assigned repository and the directory containing the entry page in **预览设置**.
- Use the available browser or desktop tool to operate the preview. The WebView tab is an interactive surface and requires a desktop or browser tool for automated interaction. Save observed results, screenshots and session references in execution_results for Reviewer. If the Worker lacks that tool, report the specific remaining operations and the in-app preview as an available way to collect them.
- Reuse applicable cases and observations for the current candidate before collecting gaps. Reviewer sends a concrete operation and expected result through Watcher to Worker; no separate human executor registration is required for local browser work. Keep source read-only and profiles and exports writable in the execution directory. A local HTML prototype can use a scoped file:// entry. Preserve assignment, candidate, version, entry URL and session with the evidence. Legacy registered-case receipts remain historical evidence.

This workflow was informed by [Anthropic webapp-testing](https://github.com/anthropics/skills/tree/main/skills/webapp-testing) and [OpenAI Playwright](https://github.com/openai/skills/tree/main/skills/.curated/playwright).
