# TODO

## Done

- [x] Golden tests from redacted fixture DBs (`tests/fixtures/`, `tests/golden_flow.rs`)
- [x] CLI smoke tests (`tests/cli_smoke.rs`)
- [x] Doc-sync enforcement (`tests/docs_sync.rs` + `ARCHITECTURE.md` module list)
- [x] CI: `cargo test` + `cargo clippy` (`.github/workflows/ci.yml`)
- [x] MEMORY.md bootstrapped
- [x] HTML bundle (`--format html`, `src/render/html.rs`)
- [x] Subagent linking via `subComposerIds` in cursor-desktop
- [x] Web view: clicking a session renders the conversation (2026-12-18 audit — fixed `[hidden]`
      vs ID-specificity CSS bug that collapsed `#panels` to 0 height; Mermaid now lazy-loads on
      Flow tab with raw-source fallback so the Conversation tab never depends on the CDN;
      favicon 404 removed. Verified headless-browser smoke: `#panels` 0→697px, offline CDN keeps
      all turns, Flow SVG renders)
- [x] Web view on real sessions (2026-12-18 — 739-turn cursor-transcript session that built this
      crate): Mermaid silently rendered an EMPTY diagram past v11 defaults; fixed with
      `maxTextSize: 1_000_000`, `maxEdges: 20_000`, `flowchart.useMaxWidth: false` (natural size +
      scroll). Verified in headless browser: 739 `g.node` in SVG, conversation + flow both usable.
- [x] Web view syntax highlighting (2026-12-18): tool-argument JSON renders as highlighted code
      blocks (duplicate `Tool:` prefix line stripped), markdown fenced code in messages highlighted
      via lazy highlight.js (`+esm` CDN URL, graceful plain fallback offline). Verified on the real
      session: 578 code blocks (568 json / 9 bash / 1 text), 6,190 tokens, offline CDN keeps all
      turns readable.
- [x] Web view: tool calls are sub-items of their assistant turn (2026-12-18) — `linearize()` nests
      consecutive tool turns into `ConversationTurn.children` (graph-edge derived; orphan tool roots
      stay top-level). SPA renders them as collapsed `<details>` subtools inside the assistant card.
      Real session: 262 top-level turns (was 830), 230 assistants carry 568 subtools, args expand to
      highlighted JSON. Unit tests: `tools_nest_under_assistant`, `orphan_tools_stay_top_level`.
- [x] Mermaid flow diagram mirrors the nesting (2026-12-18) — assistant tool chains render inside
      `subgraph sgN["tool calls"]` clusters (`tool_owners()` DFS, same rule as `linearize`; edges
      unchanged, crossing boundaries). Golden fixture asserts cluster presence; verified in browser:
      230 clusters / 830 nodes render clean on the real session.
- [x] Mermaid label escaping for real-world content (2026-12-18) — backticks in agent messages
      (`<For>` inline code) crashed the lexer silently; `escape_label` now maps `` ` ``→`#96;` and
      `|`→`#124;` (entity codes). Verified fully offline with vendored Mermaid: 490 nodes / 215
      clusters render on the pi react→solidjs session that previously failed. Unit test
      `labels_escape_backticks_and_pipes`.
- [x] serve startup + render speed (2026-12-18): bind+serve in **0.56s** (was 17.2s blocking) —
      discovery+indexing moved to a background thread (`/api/sessions` `loading:true`, SPA polls,
      flow endpoints 503 until ready), stores indexed **in parallel** (wall time = slowest store),
      request worker pool, lazy scroll-driven highlighting (IntersectionObserver on `.turn` cards
      with time-boxed pump — see MEMORY §5.1 IO gotcha), flow-tab "rendering…" status, click-race
      guard. Tests: `loading_state_reports_loading_flag`.

**Test counts** (enforced by `tests/docs_sync.rs` — update these when adding `#[test]`):

- 33 inline unit tests (`src/`, includes 1 behind a cargo feature flag)
- 17 integration tests (`tests/`)

## Scorecard

_2026-12-18 — after html + subComposer pass_

| Dimension | Score | Notes |
|---|---:|---|
| Correctness & coverage | 5 | committed `cursor_desktop_mini.vscdb` + golden/CLI smoke |
| Store fidelity | 5 | `subComposerIds` + `task-*` orphans via `parentComposerId` |
| Maintainability | 4 | Provider/render split intact |
| Docs alignment | 5 | SPEC/README/ARCHITECTURE updated |
| Wiring & ergonomics | 5 | `html` + `html-offline` formats |
| Footprint | 4 | ~2.6MB vendored Mermaid JS in binary + html exports |
| **Total** | **29/30** | Next: vendored highlight.js for fully offline `serve` syntax highlight |

## Backends

- [x] Cursor CLI agent store (`~/.cursor/chats`, `store.db` blobs) — `cursor-cli` source + scan under `~/.cursor`
- [x] Auto-discover all stores + numbered `list` / `flow --index` / `flow --pick`
- [x] Claude Code / Codex / Pi JSONL (`jsonl_flow` + `claude-code` / `codex` / `pi` sources)
- [x] VS Code Copilot (`vscode`) — chatSessions JSON + optional `session-store.db`
- [x] IBM Bob (`ibm-bob`) — `globalStorage/ibm.bob-code/tasks/*/ui_messages.json`
- [x] Windsurf / Devin (`vscode_chatdata` on workspace `state.vscdb`)
- [x] OpenCode (`opencode.db`, legacy + v2 message tables)
- [x] LangSmith offline export JSON/JSONL (`langsmith` source, `child_runs` trees)

## Visualization

- [x] Offline HTML export (`--format html-offline`: no CDN, Mermaid source + ASCII tree in one file)
- [x] Vendored Mermaid 11.6.0 in browser for offline **rendered** diagram (`/vendor/mermaid.min.js`,
      embedded in `--format html`; SPA falls back to jsDelivr ESM only if vendored script fails)
- [x] Link `task-toolu_*` / `task-*` composers via `parentComposerId` (and siblings); hide from
      top-level `list` when parent-linked (`cursor_desktop.rs`, golden test 2026-12-18)

## LangGraph

- [x] Optional msgpack decode for `writes.value` on branch nodes (`--features langgraph-msgpack`)

## Quality

- [x] Web view: `agentops serve` prints per-store indexing progress on stderr before listen
      (`list_session_catalog_with_progress`, 2026-12-18)
- [x] Web view: `updated_at` RFC 3339 UTC (`time_util.rs`); catalog sorts by unix key, not Debug strings
      (2026-12-18 loop pass)
- [x] Web view: `/api/flow` fetches use `AbortController` so a slow response cannot overwrite a newer
      selection (2026-12-18)
- [x] Redacted `cursor_desktop_mini.vscdb` committed fixture (`tests/fixtures/`, golden + CLI smoke)
- [x] `cargo llvm-cov --summary-only` job in CI (default + `langgraph-msgpack`; no hard threshold yet)