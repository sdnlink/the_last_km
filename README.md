# Auto Monitor

A protocol pipeline for coding tasks: Worker implements and collects evidence; Reviewer plans and accepts; the coordinator validates messages, independently runs approved checks, persists checkpoints and publishes checked and reviewed local commits. Optional Referee diagnoses failures; Guardian watches the supervisor process.

Every code task now requires separately reviewed design documents, a real scaffold, per-function pseudocode and source contract comments before implementation and final verification. This applies to features, fixes and refactoring. Small changes may use concise artifacts; stages cannot be skipped. See [mandatory stages and legacy task migration](docs/mandatory-development-sequence.md).

[中文](README.zh-CN.md) · [Pipeline](docs/protocol-pipeline.md) · [License](LICENSE)

Licensed under the [Apache License 2.0](LICENSE). Third-party materials retain their own licenses.

[Code signing policy and Windows CI setup](docs/windows-code-signing.md): trusted signing requires an approved signing service or certificate; setup in the workflow alone does not mean a release is signed.

## Native migration

The Rust core, CLI, HTTP server and Tauri desktop live in `crates/`; `web/` contains their shared frontend. Native entry points now connect planning, independent coverage review, Worker/Reviewer/Referee cycles, per-assignment Git delivery, source-branch merging, cumulative budgets, multi-cycle evolution, attachments and legacy-task import. Python entry points remain available until full parity is accepted. See the [migration status and native setup](docs/multi-platform-migration.md). Independent evolution checks and read-only planning are documented in [native evolution](docs/native-evolution.md).

Build the GUI natively. On Linux, prepare project-local dependencies with `tools/prepare-desktop-runtime.sh`, then run `tools/build-desktop-portable.sh`. Launch `dist/native/linux-x86_64/AutoMonitor-x86_64.run` directly. This has been verified on the local glibc 2.28 host, without Docker or replacing system glibc; Python and Conda are not runtime requirements. The default Cargo build excludes desktop.

## Requirements

| Component | When it is needed |
| --- | --- |
| Linux, Bash, and Python 3.11+ with `venv` | Required for the source installer. It creates a project-local environment and uses pip to install the package. |
| Git | Required for local code commits and parallel task worktrees. Configure a commit author before starting. |
| Agent CLIs | Required when running tasks. Install and authenticate the worker and reviewer you plan to use. Both must be able to run independently. |
| Node.js and npm | Needed for npm-based Agent installation. JavaScript and inline HTML function checks require Node.js 22. |
| Bubblewrap (`bwrap`) | Required for `strict` isolation, which the web console enables for reviewers by default. |
| Project toolchain | Install the target project's build tools, dependencies, and test runners in the task environment. |

The base Python package uses the standard library. The web console needs no frontend build. Additional function parsers are available through the `languages` extra.

## Install

```sh
git clone https://github.com/sdnlink/the_last_km.git
cd the_last_km
cargo build -p auto-monitor-cli -p auto-monitor-web
./install.sh --start
```

The installer creates or reuses `.venv` and installs Auto Monitor there. Open `http://127.0.0.1:8765`. The first visit to the homepage opens the setup guide, which checks task prerequisites and walks you through installing, authenticating and enabling the agents you choose. Later, start the console with `./start.sh`.

For function checks in TypeScript/TSX, Go, Rust, Java, C/C++, C#, Kotlin, Swift, Ruby, PHP, Lua, or Bash, install the optional parsers in the same environment:

```sh
./install.sh --languages
```

Activate `.venv` to use the installed CLI. Check the installation and available CLIs:

```sh
. .venv/bin/activate
auto-monitor --version
auto-monitor providers
auto-monitor doctor --cwd /path/to/project
auto-monitor selftest
```

`providers` checks CLI discovery. `doctor` checks local prerequisites. Neither verifies authentication or model access. `selftest` uses local fixtures and makes no model calls.

Configure a Git author in the target repository if one is not already set:

```sh
git -C /path/to/project config user.name "Your Name"
git -C /path/to/project config user.email "you@example.com"
```

## Supported workers and reviewers

The table describes the adapters included in this project. Use the identifier in the first column with `--provider` for the worker or `--reviewer` for the reviewer.

| Agent identifier | CLI executable | Default worker mode | Reviewer support |
| --- | --- | --- | --- |
| `codex` — Codex | `codex` | `full-access` | Yes, `read-only`. |
| `claude` — Claude Code | `claude` | `bypassPermissions` | Yes, `plan`. |
| `grok` — Grok | `grok` | `bypassPermissions` | Yes, `plan`. |
| `antigravity` — Antigravity CLI | `agy` | `bypass` | Yes, `plan`. |
| `gemini` — Gemini CLI | `gemini` | `yolo` | Yes, `plan`. |
| `cursor` — Cursor Agent | `cursor-agent` | `force` | Yes, `plan`. |
| `codebuddy` — CodeBuddy | `codebuddy` | `bypassPermissions` | Yes, `plan`. |
| `copilot` — GitHub Copilot CLI | `copilot` | Automatic execution | Worker only. |
| `hermes` — Hermes | `hermes` | `yolo` | Worker only. |
| `kimi` — Kimi Code CLI | `kimi` | `auto` | Worker only. |
| `glm` — GLM | `claude`, with a separate GLM profile | `bypassPermissions` | Yes, `plan`. |
| `deepseek` — DeepSeek | `claude`, with a separate DeepSeek profile | `bypassPermissions` | Yes, `plan`. |
| `paseo` — Paseo daemon | `paseo` | Depends on the selected backend | Claude backend in `plan` mode only. |
| `command` — Custom command | Your `--exec` template | Defined by the template | Worker only; CLI configuration. |

Copilot, Hermes, Kimi, and CodeBuddy start a new CLI session for each turn; the watcher supplies the current assignment and previous feedback. Other adapters can resume worker sessions where supported. Native reviewers enforce their supported review modes; `strict` isolation adds an OS-level read-only boundary using Bubblewrap.

`auto-monitor providers` lists discovery results on your machine. Install and authenticate each role you select; a discovered executable alone does not confirm that it can reach a model.

## Configure agents

Open **Agents** in the web console and click an agent's name to configure its model, endpoint, authentication, and executable path. You can use an existing CLI installation or install one from that page. Installation progress appears above the agent list.

Complete any required CLI login in a terminal under the same user account that runs Auto Monitor. The reviewer must support a read-only or planning mode. See [agent configuration](console/AGENT_SETUP.md) for the available roles and settings.

To use an agent profile saved by the native console, select the role in native task JSON and point `--native-data-dir` at the console's data directory. The Python compatibility executor still reads `AUTO_MONITER_AGENT_SETTINGS`.

In the agent configuration dialog, enable the agent and choose its default model. Leave the executable path empty for automatic discovery, or provide an absolute path. Leave an existing saved key empty to retain it; use the clear-key option to remove it. GLM and DeepSeek require their own API-key profiles. Kimi API-key configuration also requires a model ID and the appropriate interface type.

The console launches tasks with these profiles automatically. When running it as a service, authenticate and export any required environment variables for the service user before startup. Installation and CLI detection do not test account quota or model access.

## Run a task

```sh
.venv/bin/python -m auto_monitor run 'Implement and verify the requested behavior' \
  --cwd /absolute/project --provider codex --reviewer codex \
  --check 'python3 -m unittest discover -s tests -q' \
  --max-runtime 10h --max-agent-calls 1000
```

Checks are optional input. The Reviewer defines observable acceptance, the Worker prepares dependencies and collects evidence, and the native controller runs approved checks and records exit statuses. By default, a task has a budget of 10 hours and 1,000 role calls. On Linux, the controller uses Bubblewrap for direct role and check processes. See the [pipeline and console migration](docs/multi-platform-migration.md).

See the [console guide](console/README.md), [CLI reference](docs/cli-reference.md), [acceptance and evidence](QUALITY_POLICY.md#验收与证据), and [operations](OPERATIONS.md).

## Resume and retain evidence

Resume with the original run directory and `--resume`. Existing candidates, accepted work, original evidence and cumulative budgets are retained. Captured role results are reused before launching another call. Approved commits remain local.

The Python compatibility path remains available for `--guard`, `--provider command`, existing Python console catalogs and historical evolution `--recover` operations. To migrate a stopped task, pass `--native-task`, `--resume` and the original `--run-dir`. See the [CLI reference](docs/cli-reference.md).
