# agentops specification

## Goals

1. Read-only access to local agent persistence (no network).
2. Normalize disparate formats into a single **flow graph** (nodes + directed edges).
3. Emit visualizations suitable for debugging and documentation (Mermaid, DOT, text).

## Flow graph

- **Session**: `id`, optional `title`, `source`, optional `path` hint.
- **Node**: stable `id`, `label`, `kind` (`user` | `assistant` | `tool` | `checkpoint` | `graph_node`).
- **Edge**: `from`, `to`, optional `label`.

Sequential conversation steps link each node to the next at the turn level; tool nodes fan out from the parent assistant (or user) bubble and link forward to the next turn.

## CLI

| Command | Description |
| --- | --- |
| `sources` | Print detected store paths and source kinds |
| `list` | Numbered catalog: all sessions from every discovered store |
| `flow [<id>]` | Render a session (`--format mermaid\|dot\|text\|html`) |
| `serve` | Loopback HTTP UI: searchable session table + flow viewer (`--port`, `--bind`, `--no-open`) |

Global flags: `--path`, `--source auto|cursor-desktop|cursor-transcript|cursor-cli|claude-code|codex|pi|vscode|ibm-bob|windsurf|devin|opencode|antigravity|langgraph`, `--index <n>` (from `list`).

Session selection: **`--index`** (1-based row from `list`), **`flow --pick`** (interactive), or **`flow <id>`** (prefix match; ambiguous prefixes list matching rows and ask for `--index`).

`discover_stores()` scans: Cursor global `state.vscdb`, `~/.cursor/projects` transcripts, `~/.cursor/chats` and nested `store.db`, LangGraph SQLite under `~/.cursor` and common cache dirs, plus `AGENTOPS_DB`.

## Non-goals (v0.1)

- Editing or exporting back to host apps
- Full msgpack decode of LangGraph checkpoint blobs (metadata and routing only)
- Public/hosted web app (`serve` is **local loopback only**; standalone `html` export still uses Mermaid CDN when opened)