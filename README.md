# agentops

CLI to **list sessions** and **visualize agent flows** from popular local agent databases.

## Supported stores

| Source | Detection | Flow model |
| --- | --- | --- |
| **cursor-desktop** | `~/Library/Application Support/Cursor/User/globalStorage/state.vscdb` (and Linux/Windows equivalents) | User → assistant turns; each tool call (`toolFormerData`) is a node |
| **cursor-transcript** | `~/.cursor/projects/**/agent-transcripts/**/*.jsonl` | User messages; parallel `tool_use` blocks per assistant line |
| **cursor-cli** | `~/.cursor/chats/**/store.db` | User / assistant / tool turns from embedded chat blobs |
| **claude-code** | `~/.claude/projects/**/*.jsonl` (or `CLAUDE_CONFIG_DIR`) | JSONL user / assistant / tool_use flow |
| **codex** | `~/.codex/sessions/**/*.jsonl` | Same JSONL flow model as Claude Code |
| **pi** | `~/.pi/agent/sessions/**/*.jsonl` | Same JSONL flow model |
| **vscode** | `…/Code/User/workspaceStorage/**/chatSessions/*.json`, `emptyWindowChatSessions`, Copilot `session-store.db` | Copilot chat requests/tools per turn |
| **ibm-bob** | `…/IBM Bob/User/globalStorage/ibm.bob-code/tasks/{uuid}/ui_messages.json` (+ Insiders, Bob-IDE) | Roo-style Bob tasks: user/assistant, tools, subtasks |
| **windsurf** | `…/Windsurf/User/workspaceStorage/**/state.vscdb` | Cascade / AI chat JSON in `ItemTable` |
| **devin** | `…/Devin/User/workspaceStorage/**/state.vscdb` | Same VS Code–style chatdata keys |
| **opencode** | `~/.local/share/opencode/opencode.db` (and XDG variants) | `session` + `session_message` rows |
| **antigravity** | `~/.gemini/**/conversations/*.db` | `steps` table sequence |
| **langgraph** | SQLite files containing `checkpoints` + `writes` tables | Checkpoint chain + `branch:to:*` routing writes as graph edges |
| **langsmith** | Offline export JSONL/JSON (`~/langsmith_exports`, `LANGSMITH_EXPORT_DIR`) | `child_runs` tree → user / llm / tool / chain nodes |

## Install

```bash
cargo install --path .
# or
cargo build --release && cp target/release/agentops ~/.local/bin/
```

## Usage

```bash
# Discover every local store (IDE DB, transcripts, CLI chats, LangGraph SQLite, …)
agentops sources

# Numbered catalog across all discovered stores
agentops list

# Browse in a local web UI (list + Mermaid viewer)
agentops serve
# Optional: agentops serve --port 7420 --no-open

# Choose by list number or interactive prompt
agentops flow --index 3 --format html -o flow.html
agentops flow --pick

# Or target one store / session id
agentops list --source cursor-desktop
agentops flow <composer-id> --source cursor-desktop

# Render flow as Mermaid (default), Graphviz DOT, or ASCII tree
agentops flow <session-id> --format mermaid
agentops flow <session-id> --format dot -o flow.dot
agentops flow <session-id> --format text
agentops flow <session-id> --format html -o flow.html   # self-contained HTML (~2.6MB vendored Mermaid)
agentops flow <session-id> --format html-offline -o flow-offline.html   # small file; Mermaid source + ASCII tree
```

Environment overrides (common):

- `AGENTOPS_DB` — default single DB when `--path` is omitted (desktop / langgraph)
- `CURSOR_DESKTOP_USER_DIR` — Cursor `User` directory (parent of `globalStorage/`)
- `CLAUDE_CONFIG_DIR` — Claude Code config root (`projects/` under it holds JSONL)
- `VSCODE_USER_DIR` — VS Code `User` directory (`…/Code/User`)
- `IBM_BOB_USER_DIR` or `IBM_BOB_TASKS_DIR` — IBM Bob `User` or `…/ibm.bob-code/tasks`
- `WINDSURF_WORKSPACE_STORAGE` / `DEVIN_WORKSPACE_STORAGE` — workspaceStorage roots

See [MEMORY.md](./MEMORY.md) for store-format notes and more overrides (`PI_*`, OpenCode XDG, etc.).

## Example (Mermaid)

```mermaid
flowchart TD
  n0["user: migrate react to solidjs"]
  n1["assistant"]
  n2["tool: Read"]
  n0 --> n1
  n1 --> n2
```

Paste Mermaid output into [mermaid.live](https://mermaid.live) or any Markdown viewer that supports Mermaid.

## Docs

- [SPEC.md](./SPEC.md) — behavior and CLI contract
- [ARCHITECTURE.md](./ARCHITECTURE.md) — module layout
- [TODO.md](./TODO.md) — backlog and quality items
- [MEMORY.md](./MEMORY.md) — store formats and parsing conventions
- [AGENTS.md](./AGENTS.md) — contributor / agent development loop

## Development

```bash
cargo test --all-targets   # unit + integration + doc-sync
cargo test --all-targets --features langgraph-msgpack   # LangGraph write blob previews
cargo clippy --all-targets -- -D warnings
```

CI runs the same checks on push/PR (`.github/workflows/ci.yml`, **stable** rustc). MSRV **1.90** in `Cargo.toml` (`edition = "2024"` + `anyrepair` 0.2). `AGENTS.md` and `MEMORY.md` are **gitignored** (local agent notes); module layout is enforced via `ARCHITECTURE.md` in `tests/docs_sync.rs`.

## License

Apache-2.0