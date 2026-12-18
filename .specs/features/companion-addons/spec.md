# Companion addons specification

## Problem Statement

Tanuki's current talk mode targets a single active assistant bridge. Users need optional pet conversations powered by hardware-appropriate Ollama models or their own OpenAI or Anthropic accounts, with the same desktop interaction and a personality that follows the active pet.

## Goals

- Introduce built-in addons with independent settings, lifecycle, commands, and event subscriptions.
- Offer Orchestrator and AI Companion in Settings → Addons.
- Get from enabling AI Companion to a first reply with minimal setup, including in-app Ollama downloads.
- Let users define a pet's voice and selectively let the pet act through Tanuki.

## Out of Scope

| Feature | Reason |
| --- | --- |
| Third-party executable addons, WASM and Pet Studio | Separate package and runtime design |
| Voice, image generation and autonomous workflows | Separate interaction and capability contracts |
| Arbitrary shell, filesystem or MCP access from AI Companion | The first action set is limited to Tanuki features |

## Assumptions & Open Questions

| Assumption / decision | Chosen default | Rationale | Confirmed? |
| --- | --- | --- | --- |
| Conversation routing | One active talk addon, with configuration retained for inactive addons | Conflicting runtimes cannot start together and unrelated addons can coexist | n |
| Setup | Probe local Ollama on enable, reuse existing models, ask before downloading or calling cloud | Fast setup with explicit resource and account choices | n |
| History | Session only by default, optional local history scoped to pet and provider/model | Limits accidental disclosure | n |
| Pet actions | Follow-up milestone with confirmation for creating a timer or note | Delivers chat first and bounds side effects | n |
| Platforms | Linux and Windows using current desktop surfaces | Matches the current working tree | n |

**Open questions:** none blocking the draft. Proposed defaults above are pending review.

## User Stories

### P1: Optional addons and existing Orch setups

**User Story** — As a Tanuki user, I want to control addons independently and retain my existing Orch setup.

**Acceptance Criteria**

- ADDON-01 — WHEN a profile with an active assistant bridge is upgraded THEN Tanuki SHALL migrate it to an enabled Orchestrator addon with its selected manifest and talk target preserved.
- ADDON-02 — WHILE a built-in addon is disabled, Tanuki SHALL reject its commands and stop its background work and event delivery, including discarding late replies.
- ADDON-03 — WHEN the user activates a different talk addon THEN Tanuki SHALL release the old addon’s exclusive talk capability before starting the new one, preserve explicit core commands, and leave unrelated addons active.

**Independent Test** — Upgrade an Orch profile, configure both talk addons, switch the active one during a reply, and verify an unrelated addon stays active.

### P1: First-run provider setup

**User Story** — As a user, I want a working default and access to settings when I need them.

**Acceptance Criteria**

- SETUP-01 — WHEN AI Companion is enabled for the first time THEN Tanuki SHALL check loopback Ollama and present installed models or setup guidance according to the result.
- SETUP-02 — WHEN the selected Ollama model is missing and the user confirms its download THEN Tanuki SHALL show progress, provide cancel and retry, and mark it ready only when Ollama lists it.
- SETUP-03 — WHEN the user selects OpenAI or Anthropic THEN Tanuki SHALL accept a masked API key, validate the selected model with an explicit connection check, and store the key in OS-backed credential storage when available.
- SETUP-04 — WHEN the user changes advanced settings THEN Tanuki SHALL validate and save provider-specific overrides with a reset to defaults.

**Independent Test** — Complete setup with installed Ollama models, an empty Ollama library, and each cloud provider using test adapters.

### P1: Pet conversations and personality

**User Story** — As a user, I want to talk to the current pet and hear its own voice.

**Acceptance Criteria**

- CHAT-01 — WHEN the user sends a message from the pet, palette, or Conversation view THEN Tanuki SHALL stream AI Companion replies into the shared conversation view and show a bounded pet preview.
- CHAT-02 — WHEN a turn starts THEN AI Companion SHALL build its prompt from the active pet's selected profile or the default profile.
- CHAT-03 — WHEN a conversation is cancelled, fails, or changes target THEN Tanuki SHALL end its busy state and exclude unfinished replies from future model context.
- CHAT-04 — WHILE local history saving is off, Tanuki SHALL keep AI Companion transcripts in memory. WHEN the user clears a conversation THEN Tanuki SHALL delete its transcript from memory and local storage.

**Independent Test** — Send messages through each surface, switch pets mid-stream, restart with history on and off, and clear a conversation.

### P2: Pet reactions and actions

**User Story** — As a user, I want the pet to react and help with small tasks.

**Acceptance Criteria**

- ACT-01 — WHEN a reply provides a recognized emotion THEN Tanuki SHALL map it through a fixed table to an installed animation or a safe fallback.
- ACT-02 — WHEN AI Companion suggests a supported Tanuki action THEN Tanuki SHALL validate its parameters and execute it only once after the user confirms.

**Independent Test** — Use fixtures for a happy reaction, invalid action, rejected proposal, and a repeated confirmation.

## Edge Cases

Unreachable server, missing model, disk full, cancelled or interrupted download, locked credential store, invalid key, unavailable or rate-limited model, fragmented or truncated stream, duplicate submit, concurrent disable or pet switch, deleted pet pack, broken personality metadata, failed history write, and pending Orch approval during target switch.

## Requirement Traceability

| Requirement ID | Story | Phase | Status |
| --- | --- | --- | --- |
| ADDON-01 | Upgrade | Foundation | Pending |
| ADDON-02 | Lifecycle | Foundation | Pending |
| ADDON-03 | Routing | Foundation | Pending |
| SETUP-01 | Detection | Providers | Pending |
| SETUP-02 | Model manager | Providers | Pending |
| SETUP-03 | Cloud setup | Providers | Pending |
| SETUP-04 | Advanced settings | Providers | Pending |
| CHAT-01 | Shared talk | Conversation | Pending |
| CHAT-02 | Personality | Conversation | Pending |
| CHAT-03 | Turn lifecycle | Conversation | Pending |
| CHAT-04 | History | Conversation | Pending |
| ACT-01 | Reactions | Actions | Pending |
| ACT-02 | Actions | Actions | Pending |

## Success Criteria

A fresh user can start an Ollama conversation and download a missing model entirely within Tanuki once Ollama is installed and running. OpenAI and Anthropic users can set up chat with a model and their own key. An upgraded Orch user can continue using talk, external replies, attachments, and approvals. A disabled AI Companion starts no provider requests or downloads.
