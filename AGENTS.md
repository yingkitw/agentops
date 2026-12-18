# Agent Development Loop

This document defines the continuous improvement cycle for the **agentops** crate — a Rust CLI that lists sessions and visualizes agent flows from popular local agent databases (read-only).

## Project Structure

```
.
├── src/
│   ├── lib.rs                    # crate root, module declarations, public re-exports
│   ├── main.rs                   # CLI entry (clap): sources, list, serve, flow
│   ├── error.rs                  # AgentOpsError + Result alias (thiserror)
│   ├── json_util.rs              # serde_json parse with anyrepair fallback
│   ├── mermaid_vendor.rs         # vendored Mermaid 11.6.0 JS (`web/vendor/`)
│   ├── message_text.rs           # parse XML/JSON user blobs → titles + body text
│   ├── model.rs                  # SessionMeta, FlowGraph, FlowNode, FlowEdge, NodeKind
│   ├── detect.rs                 # discover stores; cursor paths; classify_path
│   ├── store.rs                  # SourceKind, AgentStore trait, open_store, session resolve
│   ├── time_util.rs              # RFC 3339 session timestamps + catalog sort keys
│   ├── catalog.rs                # merged numbered session list across StoreRefs
│   ├── providers.rs              # lib.rs module; implementations under providers/
│   ├── render.rs                 # lib.rs module; implementations under render/
│   ├── web.rs                    # lib.rs module; implementations under web/
│   ├── web/mod.rs                # local browser (`serve`): tiny_http + `/api/sessions` + `/api/flow/{n}` + `/view/{n}`
│   │   ├── index.html            # embedded session browser SPA
│   │   └── vendor/               # mermaid-11.6.0.min.js (MIT)
│   ├── providers/
│   │   ├── mod.rs
│   │   ├── cursor_desktop.rs     # Cursor IDE globalStorage/state.vscdb (cursorDiskKV)
│   │   ├── cursor_transcript.rs  # ~/.cursor/projects/**/agent-transcripts/*.jsonl
│   │   ├── cursor_cli.rs         # ~/.cursor/chats/**/store.db
│   │   ├── jsonl_flow.rs         # shared JSONL turn + tool parsing (Claude Code, Codex, Pi)
│   │   ├── claude_code.rs        # ~/.claude/projects/**/*.jsonl
│   │   ├── codex.rs              # ~/.codex/sessions/**/*.jsonl
│   │   ├── pi_agent.rs           # ~/.pi/agent/sessions/**/*.jsonl
│   │   ├── opencode.rs           # opencode.db (session + session_message)
│   │   ├── vscode_chatdata.rs    # Windsurf / Devin workspaceStorage state.vscdb chat keys
│   │   ├── vscode.rs              # VS Code Copilot chatSessions JSON + session-store.db
│   │   ├── ibm_bob.rs             # IBM Bob globalStorage/ibm.bob-code/tasks (ui_messages.json)
│   │   ├── windsurf.rs
│   │   ├── devin.rs
│   │   ├── antigravity.rs        # ~/.gemini/**/conversations/*.db (steps)
│   │   ├── langgraph.rs          # LangGraph SqliteSaver checkpoints + writes
│   │   ├── langsmith.rs          # offline LangSmith run export JSONL/JSON
│   │   └── langgraph_msgpack.rs  # optional `langgraph-msgpack` write previews
│   └── render/
│       ├── mod.rs                # RenderFormat, render_graph, write_output
│       ├── mermaid.rs            # flowchart TD
│       ├── dot.rs                  # Graphviz digraph
│       ├── html.rs               # single-page HTML + vendored Mermaid
│       ├── conversation.rs         # linearize FlowGraph → API turns (web serve)
│       └── text.rs                 # ASCII tree walk
├── tests/
│   ├── fixtures/transcript_mini.jsonl
│   ├── fixtures/cursor_desktop_mini.vscdb  # redacted cursorDiskKV sample
│   ├── fixtures/langsmith_mini.jsonl
│   ├── golden_flow.rs            # transcript + cursor-desktop fixture graphs
│   ├── cli_smoke.rs              # CARGO_BIN_EXE_agentops list/flow
│   ├── docs_sync.rs              # AGENTS/ARCHITECTURE/TODO drift checks
│   └── langgraph_store.rs
├── .github/workflows/ci.yml
├── Cargo.toml                    # edition 2024; clap, rusqlite, anyrepair, walkdir, …
├── Cargo.lock
├── README.md                     # user-facing install + usage
├── SPEC.md                       # CLI contract, flow graph model, non-goals
├── ARCHITECTURE.md               # providers, parsing pipeline, rendering
├── TODO.md                       # backends, viz, quality backlog
├── MEMORY.md                     # institutional knowledge (create/maintain per loop)
└── AGENTS.md                     # this file — how agents work the backlog
```

**Crate modules declared in `lib.rs`**: `catalog`, `detect`, `error`, `json_util`, `message_text`, `model`, `providers/` (tree), `render/` (tree), `store`, `time_util`, `web/`.

## The Loop

### 0. Consult MEMORY.md Before Starting
**CRITICAL**: Always begin each task by reading relevant sections of `MEMORY.md`. This prevents:

- Re-parsing store formats that are already documented (Cursor `bubbleId` / `toolFormerData`, LangGraph `branch:to:*`, JSONL `tool_use`)
- Breaking read-only guarantees or copying SQLite without WAL sidecars
- Inventing new graph semantics that fight existing `FlowGraph` consumers
- Ignoring reverse-engineered format drift between Cursor versions

**How to consult MEMORY.md**:

1. Search for keywords related to your task (e.g., `cursorDiskKV`, `composerData`, `toolFormerData`, `checkpoint`, `mermaid`, `prefix match`)
2. Read pattern sections for proven parsing and labeling approaches
3. Follow established conventions unless there is a clear, tested reason to diverge
4. If MEMORY.md lacks relevant patterns, note the gap during harvest (Step 4)

If `MEMORY.md` does not exist yet, bootstrap it from `ARCHITECTURE.md`, `SPEC.md`, and the first harvest after your task.

### 1. Complete Remaining TODO Items
Pick the next highest-priority item from `TODO.md` (or `ARCHITECTURE.md` if the task is architectural). If no high-priority items remain, run competitive intelligence (Step 8) to seed new work. Implement with minimal, focused changes. Do not add speculative features.

### 2. Create Tests and Examples
For every new capability:

- Add inline `#[cfg(test)] mod tests` in the relevant source file when logic is unit-testable without a live user DB
- Add integration tests under `tests/` for provider behavior (fixture SQLite, redacted JSONL snippets, golden graphs)
- Add CLI smoke coverage when a new subcommand or flag ships (stdout shape, exit code, prefix session resolution)
- When `tests/docs_sync.rs` exists: keep AGENTS.md structure and TODO.md test counts aligned — `cargo test` should fail on doc drift

### 3. Ensure `cargo test` Passes
Run the full test suite:

```bash
cargo test                  # unit + integration tests
cargo clippy                # lint pass (warnings acceptable but noted)
```

Fix any failures before proceeding. Prefer opening user databases **read-only** (`SQLITE_OPEN_READ_ONLY`); never require write access for visualization.

### 4. Harvest to MEMORY.md
After each completed feature, extract patterns and best practices:

- **Success patterns**: Store detection, parsing, graph construction that should be repeated
- **Anti-patterns**: Writing to host DBs, assuming single JSON shape across Cursor versions, chaining tools incorrectly in transcripts
- **Agent-store domain knowledge**: Key prefixes, bubble types, WAL files, env overrides (`CURSOR_DESKTOP_USER_DIR`, `AGENTOPS_DB`)
- **Rust patterns**: `AgentStore` trait, provider boundaries, `FlowGraph` edge conventions
- **Testing patterns**: Tempdir SQLite fixtures, redacted blobs, prefix ID resolution tests

Add these to `MEMORY.md` with clear categories and references to specific files/lines.

**Harvest Quality Checklist**:

- [ ] Added success patterns with code examples where useful
- [ ] Documented anti-patterns with what to avoid instead
- [ ] Included store-format gotchas and version drift notes
- [ ] Referenced specific files/lines for future lookup
- [ ] Used existing MEMORY.md categories or created new ones if needed
- [ ] Made entries searchable with relevant keywords
- [ ] Noted gaps found in MEMORY.md during Step 0 consultation

### 5. Loop Back to Step 1
Return to `TODO.md` and pick the next item. Repeat until the backlog is clear.

### 6. Audit and Optimize
After each batch of features, perform a quality pass:

- **Maintainability**: Small providers; parsing separated from rendering; no god-modules
- **Docs alignment**: README/SPEC/ARCHITECTURE/TODO/MEMORY/AGENTS match the implementation
- **Leanness**: Remove dead code, unused imports, speculative abstractions
- **Wiring**: New backends implement `AgentStore`, register in `detect` / `open_store`, document in README and SPEC
- **Small footprint**: Avoid heavy deps; optional features behind Cargo features (e.g. LangGraph msgpack)
- **Consistency**: Rust 2024 edition, `thiserror` for errors, read-only SQLite
- **Correctness**: Graph node counts and edges must match session semantics documented in SPEC
- **CRAP score**: Evaluate change risk with the CRAP metric (Change Risk Anti-Patterns):
  `CRAP = comp² × (1 − coverage)³ + comp`
  - CRAP ≈ `comp`: well-covered — safe to change
  - CRAP ≫ `comp`: add tests first, then simplify
  - Keep new code under CRAP ≈ 30; treat CRAP > 100 as a red flag
  - Tools: `cargo-llvm-cov` / `cargo-tarpaulin` for coverage

### 7. Score the Codebase and Improve the Weakest Area
After the audit pass (Step 6) — or when the backlog runs dry — score health, then fix the single weakest dimension.

**Scorecard** — score each dimension 0–5, evidence-based:

| Dimension | Evidence to check |
|---|---|
| Correctness & coverage | `cargo test` green; integration fixtures for each provider; prefix/ambiguous ID behavior tested |
| Store fidelity | Parsed flows match known sessions (manual spot-check or golden Mermaid/DOT snippets) |
| Maintainability | CRAP, clippy warnings, provider/render separation |
| Docs alignment | README/SPEC/ARCHITECTURE/TODO/MEMORY/AGENTS match code |
| Wiring & ergonomics | `agentops sources/list/flow` cover new backends; env vars documented |
| Footprint | Dependency weight; no network calls in core path |

Total is /30. Record dated scorecards in `TODO.md` when useful.

**Improve the weakness**:

1. Pick the lowest-scoring dimension (tie-break: highest user impact)
2. Turn the fix into a concrete `TODO.md` item with success criteria and tests
3. Execute through Steps 1–4
4. Re-score after the fix

### 8. Competitive Intelligence
Research tools that read or visualize agent session data (e.g. **txcript**, **cursaves**, **cross_agent_session_resumer**, LangGraph checkpoint introspection, vendor export formats). Identify capabilities this project lacks. Add the most valuable gaps to `TODO.md`. Prioritize read-only local inspection and stable graph output.

#### Web Research with the `web2md` MCP Server
Web research in this loop (competitive intelligence, reverse-engineered format notes, docs lookup) should go through the **`web2md`** MCP server (`https://web2md.net/api/mcp`) instead of ad-hoc HTML fetching when available.

**Tool**: `fetch` — required argument `url`; use `main_content=true` for docs/README pages, `max_length` for long pages, `format="links"` for discovery.

If web2md is unavailable, fall back to another fetch tool and harvest durable patterns into `MEMORY.md`.

### 9. Update Documentation
Keep project docs aligned with the implementation. Root docs (required):

- **`README.md`**: Install, supported stores, CLI examples
- **`ARCHITECTURE.md`**: Provider pattern, parsing pipelines, rendering
- **`TODO.md`**: Backlog, done section, optional scorecards
- **`SPEC.md`**: CLI commands, flow graph model, non-goals
- **`MEMORY.md`**: Store formats, parsing conventions, test fixtures

Update **`AGENTS.md`** (this file) if the loop itself evolves.

## Memory System (MEMORY.md)

### Purpose
`MEMORY.md` accelerates development by:

- Preserving reverse-engineered store knowledge (undocumented vendor formats)
- Recording graph-building conventions shared across providers
- Capturing CLI and session-resolution edge cases
- Onboarding contributors and agents quickly

### Suggested Structure

#### 1. Store Discovery & Classification
- Default paths (macOS/Linux/Windows Cursor `User` dir)
- `classify_path` rules; `AGENTOPS_DB` / `CURSOR_DESKTOP_USER_DIR`
- LangGraph file heuristics; transcript directory layout

#### 2. Cursor Desktop (`state.vscdb`)
- `cursorDiskKV` key patterns: `composerData:`, `bubbleId:`, checkpoints
- `fullConversationHeadersOnly` ordering; bubble `type` 1/2
- `toolFormerData` fields (`name`, `status`, `rawArgs`)
- WAL/`‑shm` copy guidance for consistent reads

#### 3. Cursor Transcripts (JSONL)
- Line schema: `role`, `message.content[]`, `tool_use` / `text`
- How parallel tools map to `FlowGraph` edges

#### 4. LangGraph SQLite
- `checkpoints` chain via `parent_checkpoint_id`
- `writes.channel` routing (`branch:to:<node>`)
- Limits of metadata-only parsing vs msgpack decode

#### 5. Flow Graph & Rendering
- `NodeKind` usage; label truncation; Mermaid ID sanitization
- When to use sequential vs fan-out edges

#### 6. Testing Patterns
- Read-only SQLite open flags
- Tempdir fixtures; never commit full user DBs
- Golden graph snippets (redacted)

#### 7. CLI Patterns
- `SourceKind` and `--source auto`
- Prefix session IDs; ambiguous prefix errors

### Maintaining MEMORY.md Quality

**When to update**: After non-trivial features, format surprises, or debugging a bad parse.

**Good entries**: Specific file/line refs, minimal examples, reasoning, keywords, dates.

**Hygiene (monthly)**: Remove stale Cursor version notes, verify paths, consolidate duplicates.

## Principles

- **Simplicity over flexibility**: Solve the inspection/visualization problem at hand
- **Read-only first**: Never mutate host agent stores from this tool
- **Surgical changes**: Touch only what the task requires
- **Goal-driven**: Verifiable success criteria (tests, golden output, CLI smoke)
- **Test before ship**: No backend is complete without fixture-backed tests
- **Docs are code**: Drift between SPEC and providers is a bug
- **Memory first**: Consult `MEMORY.md` before work; harvest after
- **Format humility**: Vendor schemas change — document assumptions and version notes

## Mature Module Policy

**Mature modules are effectively frozen.** Do not rewrite them for style during feature work.

**A module is mature when**:

- Stable behavior with fixture/integration coverage
- Depended on by multiple providers or render paths (e.g. `model.rs`, `store.rs`, `json_util.rs`)
- Documented in MEMORY.md

**Rules**:

1. **Extend, don't edit**: New backends in `providers/`; new output formats in `render/`
2. **Wrap, don't rewrite**: Adapters for new store versions instead of breaking `FlowGraph`
3. **Bug fixes only** on mature code — minimal diff + regression test
4. **Explicit approval** for non-trivial mature-module changes
5. **Coverage over rewrite** when CRAP is high
6. **Document confusion** in MEMORY.md rather than silent behavior changes

## File Positioning and Value

### README.md
- **Audience**: Users
- **Focus**: Supported stores, quick start, `agentops list` / `agentops flow`

### SPEC.md
- **Audience**: Users and implementers
- **Focus**: CLI contract, flow graph semantics, non-goals

### ARCHITECTURE.md
- **Audience**: Contributors
- **Focus**: Providers, detection, parsing, rendering pipeline

### TODO.md
- **Audience**: Humans and agents
- **Focus**: Backends, visualization, quality; competitive intel seeds

### MEMORY.md
- **Audience**: Agents and contributors
- **Focus**: Store formats, parsing edge cases, test conventions
- **Update**: After each meaningful harvest (Step 4)

### AGENTS.md (this file)
- **Audience**: AI agents and developers
- **Focus**: The loop, memory system, principles, mature-module policy

## How These Files Work Together

1. **README.md** — what the tool does and how to run it
2. **SPEC.md** — contract for CLI and graph output
3. **ARCHITECTURE.md** — how code is organized
4. **TODO.md** — what to build next
5. **AGENTS.md** — how to work the backlog with quality and memory
6. **MEMORY.md** — what we learned about local agent stores and graphs

The loop:

Consult MEMORY.md → Complete TODO → Test → Harvest to MEMORY → Audit → Score & improve weakest → Research → Update docs

**MEMORY.md is both the starting point (Step 0) and the destination (Step 4).**