# agentops specification

## Goals

1. Read-only access to local agent persistence (no network).
2. Normalize disparate formats into a single **flow graph** (nodes + directed edges).
3. Emit visualizations suitable for debugging and documentation (Mermaid, DOT, text).

## Flow graph

- **Session**: `id`, optional `title`, `source`, optional `path` hint.
- **Node**: stable `id`, `label`, `kind` (`user` | `assistant` | `tool` | `checkpoint` | `graph_node`), optional `detail` (full body for web/HTML views).
- **Edge**: `from`, `to`, optional `label`.

Sequential conversation steps link each node to the next at the turn level; tool nodes fan out from the parent assistant (or user) bubble and link forward to the next turn.

## CLI

| Command | Description |
| --- | --- |
| `sources` | Print detected store paths and source kinds |
| `list` | Numbered catalog: all sessions from every discovered store |
| `flow [<id>]` | Render a session (`--format mermaid\|dot\|text\|html\|html-offline`) |
| `serve` | Loopback HTTP UI: searchable session table + flow viewer (`--port`, `--bind`, `--no-open`) |

Global flags: `--path`, `--source auto|cursor-desktop|cursor-transcript|cursor-cli|claude-code|codex|pi|vscode|ibm-bob|windsurf|devin|opencode|antigravity|langgraph|langsmith` (aliases: `open-code` → opencode, `bob` → ibm-bob), `--index <n>` (from `list`).

Session selection: **`--index`** (1-based row from `list`), **`flow --pick`** (interactive), or **`flow <id>`** (prefix match; ambiguous prefixes list matching rows and ask for `--index`).

`discover_stores()` (see `detect.rs`) scans, among others: Cursor desktop `state.vscdb`; `~/.cursor/projects/**/agent-transcripts`; `~/.cursor/chats` and other `store.db` files; Claude/Codex/Pi JSONL trees; VS Code / IBM Bob / Windsurf / Devin app-support dirs; OpenCode `opencode.db`; Antigravity conversation DBs; LangGraph SQLite under `~/.cursor` and cache dirs. Dedupes by `(source, path)`. Override a single DB with `AGENTOPS_DB` or pass `--path` + `--source`.

## Non-goals (v0.1)

- Editing or exporting back to host apps
- Full msgpack decode of LangGraph `checkpoint` BLOBs (optional `langgraph-msgpack` decodes `writes.value` previews on branch nodes only)
- Public/hosted web app (`serve` is **local loopback only**; `html` embeds vendored Mermaid — highlight.js in `serve` may still use CDN)