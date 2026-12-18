# Companion addons design

Draft based on Tanuki's working tree and the sibling Orchestrator bridge documentation.

## Architecture Overview

Use a compiled-in Rust registry. Each addon declares its ID, settings schema version, command descriptors and subscribed Tanuki events. The manager owns enabled state, runtime cancellation and capability checks. Native integrations and settings stay in Rust behind narrow Tauri invocations. React consumes a view of addon status and typed conversation events. The Addons page shows setup separately from activation. Orch and AI Companion can both be configured. Each declares exclusive ownership of talk mode, so only one runs at a time. A future System Monitor addon can remain enabled alongside either.

Orchestrator wraps the existing `assistant-v1` bridge, including manifest import, queue, external reply polling, attached images and approval workflows. AI Companion owns its own conversation sessions and provider clients. The manager routes talk to the exclusive capability owner, preserving slash-command precedence. Provider selection inside AI Companion stays separate from addon activation. No addon receives transcripts or can hand off a turn to another addon through the shared event bus. `/chat` opens Conversation and `/chat <message>` sends to AI Companion when ready. The pet's context menu opens the same Conversation view. The UI shows the destination before sending. Switching away from Orch stops its talk feed and stops dispatching queued messages. Unsent messages are marked as stopped in their original conversation and require an explicit resend. Already submitted turns retain their existing uncertain-delivery handling and pending approvals remain with Orch.

An adapter around the current bridge minimizes migration churn. A common provider abstraction across all three HTTP APIs is useful for streaming chat, while forcing Orch through it would erase bridge-specific semantics. An independent AI window would be simpler to wire initially but would duplicate the pet and palette routing and reply rendering.

## Code Reuse Analysis

| Existing component | Location | Planned use |
| --- | --- | --- |
| Commands, queue and event delivery | `src-tauri/src/lib.rs` | Route messages at the command entry point and reuse view updates |
| Bridge and reply feed | `src-tauri/src/integration.rs` | Wrap lifecycle and retain protocol |
| Conversation delivery states | `src-tauri/src/conversation.rs` | Share composition and rendering primitives, preserving bridge-specific states |
| Saved settings and atomic writes | `src-tauri/src/model.rs` | Version additive settings and reuse atomic persistence |
| Conversation, navigation and palette | `src/App.tsx` | Shared transcript and provider selection |
| Pet renderer | `src/PetOverlay.tsx` and native overlay modules | Reuse talk menu, balloon and existing animation priority |
| Pet metadata | `src-tauri/crates/pet/src/lib.rs` | Key addon-owned data by validated pack identity |
| Protocol reference | `../orchestrator/docs/TANUKI_POC.md` | Preserve existing configuration and verify against a live bridge |

## Components

- **Lifecycle.** Serialize enable, disable and capability changes in the backend. The Addons page offers an explicit switch from the current owner to the ready replacement. Validate the replacement first, then cancel and invalidate the old runtime before starting it. If startup or persistence fails, restore the previous owner when possible or show talk as inactive with the saved configurations available. Persist activation atomically. Mint a runtime generation for each active target and cancel its jobs on disable or switch. A request must match generation and session before emitting events or committing history. Disabling keeps settings and credentials for re-enable, and the UI exposes separate removal controls. If the selected target goes away, talk returns to standalone mode until the user chooses a target.
- **Conversation.** Use a Rust chat provider interface with streamed deltas, finish reason, cancellation and capability flags. Distinguish request and conversation IDs. Allow one active AI turn per session and show Stop during generation. Use a bounded context window with complete prior turns. Keep streamed text in Conversation, show a short throttled preview in the balloon, and use the existing working and idle behavior. AI chat starts with text input. Orch retains image attachments.
- **HTTP adapters.** Use asynchronous Rust `reqwest`: Ollama NDJSON, OpenAI Responses SSE and Anthropic Messages SSE. Normalize provider errors, usage and supported parameters at the adapter. Use provider-specific model IDs and defaults validated against current official APIs before implementation. Bound buffers and timeouts, including an inactivity timeout for streams. Retry explicit user requests without silently replaying billable or ambiguous submissions. [Ollama API](https://docs.ollama.com/api/introduction) · [OpenAI streaming](https://platform.openai.com/docs/guides/streaming-responses) · [Anthropic streaming](https://platform.claude.com/docs/en/build-with-claude/streaming)
- **Credentials.** Use Linux Secret Service and Windows Credential Manager through a Rust credential-store adapter. If the store is unavailable, offer a session-only key. Send keys from Rust to fixed official cloud hosts over TLS. Keep keys out of frontend state after submission, settings, logs, and emitted events. Ollama defaults to loopback. Require explicit opt-in to a custom remote server, show the destination, validate the URL and avoid redirects that change origin. Describe what the chosen provider receives before the first cloud request and never fall back across providers automatically.

## Model setup

On enable, check `/api/version` and `/api/tags`. If Ollama is missing or stopped, give OS-specific install/start guidance and a Retry button. If installed models exist, show them first and preselect a suitable installed model for confirmation. Also offer the catalog and custom tags. Check exact normalized tags against the server's list immediately before pulling. Deduplicate active pulls per host and tag.

| Model | Ollama tag | Approximate weights | Default guidance |
| --- | --- | --- | --- |
| Llama 3.2 1B | `llama3.2:1b` | 1.3 GB | Lightweight starter |
| Qwen 2.5 1.5B | `qwen2.5:1.5b` | 1.0 GB | Lightweight multilingual option |
| Qwen 2.5 3B | `qwen2.5:3b` | 1.9 GB | Suggested GTX 1060 starting point |
| Qwen3 4B | `qwen3:4b` | 2.5 GB | Heavier option, use non-thinking mode where supported |
| Qwen 2.5 7B | `qwen2.5:7b` | 4.7 GB | Advanced option with possible CPU offload on 6 GB VRAM |

Use the user's five suggested models for the initial catalog. Tags and download sizes can change. Validate before release and show live sizes when available. Weights exclude context and runtime overhead. Use detectable RAM/VRAM only for advisory labels and keep manual selection available. [Llama 3.2](https://ollama.com/library/llama3.2) · [Qwen 2.5](https://ollama.com/library/qwen2.5) · [Qwen3](https://ollama.com/library/qwen3)

After confirmation, stream `/api/pull` status and layer progress, showing an indeterminate state when totals are unavailable. Cancelling ends Tanuki's request and triggers a fresh inventory on return. Ollama owns server-side download and cache behavior. Offer retry and a copyable download command. Use `/api/show` for details and leave model deletion for a later model-manager update since installs are shared with other Ollama clients.

Cloud setup asks for provider, key and model. Prefill a current small or balanced model where available, with manual model ID entry and provider/account availability surfaced by Test connection. Show that cloud providers may bill usage. Common advanced options include output budget and supported sampling overrides. Ollama also exposes server address, context size, keep-alive and supported thinking settings. Initial local defaults are 2,048 context tokens, 128 output tokens and five minutes keep-alive. Unsupported parameters stay hidden.

## Data Models

- Versioned addon settings keyed by addon ID, with selected talk target and independent provider settings. AI Companion defaults off and legacy Orch migration runs once.
- Personality profiles keyed by pet pack ID. Editable fields include display name, traits, backstory, language, tone, catchphrases, slang, kaomoji frequency and reply length. Resolve user override, bundled profile, then generic pet defaults. Preview through an explicit test message. Validate lengths and schema. Keep v1 packs compatible by storing profiles in addon data and bundling only profiles Tanuki has permission to distribute.
- Snapshot pet identity and profile at turn start. On pet switch, end the old AI turn and open the matching session. Key optional local transcripts by pet and provider/model, with clear-history and new-chat actions. Saving off deletes saved AI transcripts after confirmation and retains the current session in memory. Resume history without sending it automatically. Show any interrupted reply as incomplete and exclude it from context.
- After baseline chat, allowlist emotion cues against existing animations and keep gameplay, sleep and notification precedence. Model output stays data. Action suggestions are typed objects limited to creating a bounded timer or a local note using existing Tanuki commands where possible. Bind the approval card to the exact validated arguments and a single-use request ID. Recheck active addon and session at approval. Render unknown requests as text or validation feedback.

## Error Handling Strategy

Expose actionable statuses for missing Ollama, missing model, disk or download failure, invalid credentials, inaccessible model, rate limits, and interrupted streams. Keep non-secret configuration editable when disconnected. Abort on the first terminal signal and reject stale updates after cancellation. If an optional history write fails, keep the visible session in memory and show the persistence failure.

## Risks & Concerns

| Concern | Impact | Mitigation |
| --- | --- | --- |
| Talk mode checks an active bridge throughout the working tree | Legacy entry points can diverge | Convert navigation, palette, both overlays and backend together with Orch fixtures |
| HTTP cancellation cannot recall text already transmitted | Old server work may finish | Local generation checks prevent stale effects and remote completion is best effort |
| Linux keyring availability varies | Users may be unable to persist keys | Session fallback and platform smoke tests |
| Pet profile text and model replies are untrusted | Embedded text can attempt to trigger actions | Keep actions behind typed validation, explicit confirmation and existing host behavior |
