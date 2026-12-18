# Architecture

The `lib.rs` modules are `catalog`, `detect`, `error`, `json_util`, `model`, `providers`, `render`, `store`, and `web`. Nested code lives under `providers/`, `render/`, and `web/`.

`catalog` merges sessions from every `StoreRef` into a numbered list for `list` / `flow --index`. `web` implements `serve` (loopback UI).

```
src/
  main.rs              # CLI entry (clap)
  lib.rs               # public API re-exports
  error.rs
  json_util.rs         # serde + anyrepair fallback
  message_text.rs      # XML/JSON user message → display title + body
  time_util.rs         # RFC 3339 UTC timestamps for SessionMeta.updated_at
  model.rs             # Session, FlowGraph, NodeKind
  detect.rs            # discover all known agent stores; classify_path for --path
  catalog.rs           # numbered session catalog across stores
  store.rs             # AgentStore trait + dispatch
  web/                 # tiny_http + embedded SPA for `serve`
    mod.rs             # `/`, `/api/sessions`, `/api/flow/{index}`, `/view/{index}`
    index.html
  providers/
    cursor_desktop.rs
    cursor_transcript.rs
    cursor_cli.rs
    jsonl_flow.rs      # Claude Code, Codex, Pi JSONL
    claude_code.rs
    codex.rs
    pi_agent.rs
    opencode.rs
    vscode.rs          # VS Code Copilot chatSessions + session-store.db
    ibm_bob.rs         # IBM Bob globalStorage/ibm.bob-code/tasks (ui_messages.json)
    vscode_chatdata.rs # Windsurf + Devin workspace chatdata
    windsurf.rs
    devin.rs
    antigravity.rs
    langgraph.rs
  render/
    mod.rs               # RenderFormat, render_graph, write_output
    mermaid.rs
    dot.rs
    text.rs
    html.rs              # single-page HTML; embeds mermaid:: output + jsDelivr module
    conversation.rs      # linearize graph → ConversationTurn JSON for web API
```

`discover_stores()` registers Cursor, transcripts, CLI, JSONL agents (Claude Code, Codex, Pi), VS Code, IBM Bob, Windsurf, Devin, OpenCode, Antigravity, and LangGraph SQLite under common paths; `AGENTOPS_DB` / `--path` override when set.

## Provider pattern

Each provider implements `AgentStore`:

- `source_id()` → static str
- `list_sessions()` → `Vec<SessionMeta>`
- `load_flow(session_id)` → `FlowGraph`

`detect::discover_stores()` returns ordered `StoreRef { source, path }` used by the CLI when `--source auto`.

## Cursor desktop parsing

1. Load `composerData:{id}` JSON → `fullConversationHeadersOnly` ordering.
2. For each `bubbleId:{composerId}:{bubbleId}`, load bubble JSON.
3. `type == 1` → user node; `type == 2` → assistant; nested `toolFormerData` → tool nodes.
4. `subComposerIds` on `composerData` → merged child flows with `subagent:` bridge nodes and `subComposer` edges (prefixed node ids).

## LangGraph parsing

1. Verify `checkpoints` and `writes` tables exist.
2. For a `thread_id`, walk checkpoints via `parent_checkpoint_id`.
3. For each checkpoint, read `writes` where `channel` starts with `branch:to:` → labeled edges to next nodes.

## Rendering

Pure functions `FlowGraph → String`; no side effects. Mermaid uses `flowchart TD`; DOT uses `digraph`.