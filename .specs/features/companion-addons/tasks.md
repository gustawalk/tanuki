# Companion addons implementation plan

Draft. Verification during implementation uses the full tier for provider contracts, credentials, migration and cancellation.

## Test Coverage Matrix

Existing coverage includes Rust module tests in `src-tauri/src/lib.rs` and Bun component tests in `tests/reply-markdown.test.tsx`.

| Layer | Test type | Coverage | Location |
| --- | --- | --- | --- |
| Runtime, routing, settings | Unit and integration | Migration, command ownership, lifecycle and stale event rejection | Rust modules |
| Provider and model management | Integration | Local mock HTTP for setup, streams, network and terminal errors | Rust tests |
| Conversation, profiles, actions | Unit and integration | Spec outcomes, state transitions, storage, typed actions | Rust modules |
| React and desktop | Component and manual | Setup, progress, routing, pet overlay and existing Orch UX | `tests/` and Linux/Windows smoke checks |

## Gate Check Commands

| Gate | Command |
| --- | --- |
| Rust | `cargo test --locked --workspace --manifest-path src-tauri/Cargo.toml` |
| Frontend | `bun test` and `bun run build` |
| Release | Both gates, then Linux and Windows desktop smoke and real-provider checks |

## Execution Plan

### Phase 1 — Foundation

Deliver independent addon lifecycle, migrate Orch, and enforce exclusive ownership of talk mode.

### Phase 2 — Provider setup

Deliver an Addons screen with an Ollama-first setup flow and OpenAI/Anthropic options.

### Phase 3 — Conversation

Deliver a shared streaming UX, personality editor, and optional history.

### Phase 4 — Pet reactions and actions

Deliver allowlisted animations and confirmable timer and note actions after baseline chat.

## Task Breakdown

### Phase 1

#### T1: Register built-in addons

**Depends on**: None
**Requirement**: ADDON-02
**Done when**: Disable cancels jobs and removes commands and event subscriptions. Concurrent activation attempts cannot give two addons the talk capability. An unrelated addon stays active through a switch.
**Tests**: Rust unit and integration tests
**Gate**: Rust

#### T2: Wrap and migrate Orch

**Depends on**: T1
**Requirement**: ADDON-01
**Done when**: Upgrade twice and verify saved bridge, queue, external replies, images and approvals.
**Tests**: Rust unit and integration tests
**Gate**: Rust

#### T3: Route shared talk entry points

**Depends on**: T2
**Requirement**: ADDON-03
**Done when**: Pet, palette and Conversation route only to the visible talk owner and preserve core commands. Switching rejects late replies. A failed switch restores the prior owner when possible.
**Tests**: Rust tests and desktop smoke
**Gate**: Rust and Frontend

### Phase 2

#### T4: Implement Ollama HTTP adapter

**Depends on**: None
**Requirement**: SETUP-01 SETUP-02 CHAT-01
**Done when**: Mock version, tags, pull and chat including partial NDJSON, timeout and cancellation.
**Tests**: Rust unit and integration tests
**Gate**: Rust

#### T5: Manage Ollama inventory and pulls

**Depends on**: T4
**Requirement**: SETUP-01 SETUP-02
**Done when**: Match existing tags and prove duplicate, cancelled and failed pulls reconcile with inventory.
**Tests**: Rust unit and integration tests
**Gate**: Rust

#### T6: Implement OS credential storage

**Depends on**: None
**Requirement**: SETUP-03
**Done when**: Verify replace, remove, locked-store fallback and secret-free settings and events.
**Tests**: Rust unit and integration tests
**Gate**: Rust

#### T7: Implement OpenAI streaming adapter

**Depends on**: T6
**Requirement**: SETUP-03 CHAT-01
**Done when**: Mock model checking, streamed deltas, auth rejection and terminal responses.
**Tests**: Rust unit and integration tests
**Gate**: Rust

#### T8: Implement Anthropic streaming adapter

**Depends on**: T6
**Requirement**: SETUP-03 CHAT-01
**Done when**: Mock model checking, streamed deltas, rate limit and terminal responses.
**Tests**: Rust unit and integration tests
**Gate**: Rust

#### T9: Build Addons settings and guided setup

**Depends on**: T3, T5, T7, T8
**Requirement**: SETUP-01 SETUP-02 SETUP-03 SETUP-04
**Done when**: Exercise installed, missing and stopped Ollama, download recovery, cloud keys and advanced reset. Show Orch and AI Companion on Addons with distinct setup and active states and an explicit switch control.
**Tests**: Component tests and desktop smoke
**Gate**: Frontend

### Phase 3

#### T10: Wire streamed replies into shared talk mode

**Depends on**: T9
**Requirement**: CHAT-01 CHAT-03
**Done when**: Exercise all send surfaces, Stop, late chunks, target switches and working-state cleanup.
**Tests**: Rust tests and desktop smoke
**Gate**: Rust and Frontend

#### T11: Apply editable pet personalities

**Depends on**: T10
**Requirement**: CHAT-02
**Done when**: Verify profile fallback, style preview, pack compatibility and pet switch isolation.
**Tests**: Rust tests and desktop smoke
**Gate**: Rust and Frontend

#### T12: Persist optional transcript history

**Depends on**: T11
**Requirement**: CHAT-04
**Done when**: Verify restart, clear, no persistence by default and write failure handling.
**Tests**: Rust unit and integration tests
**Gate**: Rust

### Phase 4

#### T13: Map reply emotions to animations

**Depends on**: T12
**Requirement**: ACT-01
**Done when**: Known cues use installed states and unknown cues recover safely.
**Tests**: Rust unit and integration tests
**Gate**: Rust

#### T14: Confirm bounded timer and note actions

**Depends on**: T12
**Requirement**: ACT-02
**Done when**: Execute a valid proposal once after approval and reject invalid, stale or denied proposals.
**Tests**: Rust tests and desktop smoke
**Gate**: Rust and Frontend

## Dependency Map

```text
T1 -> T2
T2 -> T3
T4 -> T5
T6 -> T7
T6 -> T8
T3 -> T9
T5 -> T9
T7 -> T9
T8 -> T9
T9 -> T10
T10 -> T11
T11 -> T12
T12 -> T13
T12 -> T14
```

## Planning Checks

| Check | Result |
| --- | --- |
| Granularity | Each task delivers one adapter, capability or coherent interaction |
| Dependencies | Each map edge matches the task dependency |
| Test co-location | Each task includes checks for its affected layer |

## Release Checkpoints

- Smoke-test Linux and Windows with Ollama stopped, an existing model library and a fresh download. Cancel a pull and a chat and switch pets mid-stream.
- Verify the upgraded Orch flow against the sibling bridge with attachments, approvals, external replies and queued prompts.
- Check one real request for each cloud adapter with authorized test credentials. Exercise credential-store fallback with fixtures.
- Ship P1 once those paths pass. Validate action confirmation and animation priority independently for P2.
