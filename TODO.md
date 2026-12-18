# TODO

## Done

- [x] Golden tests from redacted fixture DBs (`tests/fixtures/`, `tests/golden_flow.rs`)
- [x] CLI smoke tests (`tests/cli_smoke.rs`)
- [x] Doc-sync enforcement (`tests/docs_sync.rs` + AGENTS.md module list)
- [x] CI: `cargo test` + `cargo clippy` (`.github/workflows/ci.yml`)
- [x] MEMORY.md bootstrapped
- [x] HTML bundle (`--format html`, `src/render/html.rs`)
- [x] Subagent linking via `subComposerIds` in cursor-desktop

**Test counts** (enforced by `tests/docs_sync.rs` — update these when adding `#[test]`):

- 15 inline unit tests (`src/`)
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
| **Total** | **27/30** | Next: Cursor CLI store or msgpack feature |

## Backends

- [x] Cursor CLI agent store (`~/.cursor/chats`, `store.db` blobs) — `cursor-cli` source + scan under `~/.cursor`
- [x] Auto-discover all stores + numbered `list` / `flow --index` / `flow --pick`
- [ ] Claude Code / Codex local session stores (investigate paths)
- [ ] LangSmith offline export JSON

## Visualization

- [ ] Fully offline HTML (vendored Mermaid bundle, no CDN)
- [ ] Link `task-toolu_*` composer ids discovered only in workspace index (without `subComposerIds`)

## LangGraph

- [ ] Optional msgpack decode for channel values (feature flag + `rmp-serde`)

## Quality

- [ ] Redacted copy of real `state.vscdb` snippet as committed fixture (optional)
- [ ] `cargo-llvm-cov` threshold in CI