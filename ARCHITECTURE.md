# Architecture

The `lib.rs` modules are `catalog`, `detect`, `error`, `json_util`, `model`, `providers`, `render`, and `store`. Nested code lives under `providers/` and `render/` (`providers::`, `render::`).

`catalog` merges sessions from every `StoreRef` into a numbered list for `list` / `flow --index`.

```
src/
  main.rs              # CLI entry (clap)
  lib.rs               # public API re-exports
  error.rs
  json_util.rs         # serde + anyrepair fallback
  model.rs             # Session, FlowGraph, NodeKind
  detect.rs            # locate cursor / langgraph / transcript stores
  store.rs             # AgentStore trait + dispatch
  providers/
    cursor_desktop.rs  # state.vscdb cursorDiskKV
    cursor_transcript.rs
    langgraph.rs
  render/
    mermaid.rs
    dot.rs
    text.rs
    html.rs              # single-page HTML; embeds mermaid:: output + jsDelivr module
```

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