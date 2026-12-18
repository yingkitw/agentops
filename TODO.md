# TODO

## Done

- [x] Golden tests from redacted fixture DBs (`tests/fixtures/`, `tests/golden_flow.rs`)
- [x] CLI smoke tests (`tests/cli_smoke.rs`)
- [x] Doc-sync enforcement (`tests/docs_sync.rs` + AGENTS.md module list)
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

**Test counts** (enforced by `tests/docs_sync.rs` — update these when adding `#[test]`):

- 21 inline unit tests (`src/`)
- 12 integration tests (`tests/`)

## Scorecard

_2026-12-18 — after html + subComposer pass_

| Dimension | Score | Notes |
|---|---:|---|
| Correctness & coverage | 4 | +html/subComposer tests |
| Store fidelity | 4 | `subComposerIds` merge; task-toolu id prefix not auto-discovered |
| Maintainability | 4 | Provider/render split intact |
| Docs alignment | 5 | SPEC/README/ARCHITECTURE updated |
| Wiring & ergonomics | 5 | `html` format + `-o flow.html` |
| Footprint | 5 | No new runtime deps |
| **Total** | **27/30** | Next: msgpack decode, offline HTML, serve indexing UX |

## Backends

- [x] Cursor CLI agent store (`~/.cursor/chats`, `store.db` blobs) — `cursor-cli` source + scan under `~/.cursor`
- [x] Auto-discover all stores + numbered `list` / `flow --index` / `flow --pick`
- [x] Claude Code / Codex / Pi JSONL (`jsonl_flow` + `claude-code` / `codex` / `pi` sources)
- [x] VS Code Copilot (`vscode`) — chatSessions JSON + optional `session-store.db`
- [x] IBM Bob (`ibm-bob`) — `globalStorage/ibm.bob-code/tasks/*/ui_messages.json`
- [x] Windsurf / Devin (`vscode_chatdata` on workspace `state.vscdb`)
- [x] OpenCode (`opencode.db`, legacy + v2 message tables)
- [ ] LangSmith offline export JSON

## Visualization

- [ ] Fully offline HTML (vendored Mermaid bundle, no CDN)
- [ ] Link `task-toolu_*` composer ids discovered only in workspace index (without `subComposerIds`)

## LangGraph

- [ ] Optional msgpack decode for channel values (feature flag + `rmp-serde`)

## Quality

- [ ] Web view: `agentops serve` startup can take many seconds with large catalogs (multi-store,
      thousands of sessions) and zero feedback before the server answers — print progress
      ("indexing <store>…") or make catalog load lazy per-request
- [ ] Web view: `updated_at` in `/api/sessions` leaks Rust `Debug` format (`SystemTime { tv_sec: … }`);
      format as ISO-8601 (or epoch secs) at the provider/catalog level and consider an `updated` column
      in the SPA table (sort is currently string-compare on the debug string — fragile)
- [ ] Web view: guard `/api/flow/{n}` fetches against rapid row clicks (request token / AbortController)
      so a slow response cannot overwrite a newer selection
- [ ] Redacted copy of real `state.vscdb` snippet as committed fixture (optional)
- [ ] `cargo-llvm-cov` threshold in CI