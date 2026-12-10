# Desktop integration

- `src-tauri/src/main.rs:dispatch()` and `src-tauri/crates/event/src/lib.rs:normalize_hook()` feed the user runtime datagram socket. Codex can discover the hook before the user trusts it. Settings shows the latest event received by Tanuki, which is independent of desktop popup settings.
- `src-tauri/src/lib.rs:run_overlay()` adds agent completions to the Inbox and uses freedesktop notifications when the overlay is disabled. Permission events are ignored. The Settings test follows the same visibility preference.
- `src-tauri/tauri.conf.json` and `src-tauri/src/lib.rs:open()` create the WebKit palette on demand. Include WebKit child processes when measuring memory. Count proportional set size to allocate shared pages fairly. Measure with the palette open and after closing it.
- `src-tauri/src/overlay.c:begin_drag()` maps temporary input surfaces on the other outputs for the duration of the drag. GDK monitor origins translate pointer positions across outputs. The primary layer moves to the destination after drop. The right-click menu is drawn inside the primary layer and works without an application window behind it.
- `src-tauri/src/speech.rs` chooses notification wording and queues milestones and deadlines for the balloon. Inbox and desktop titles retain the event labels.
- `src-tauri/src/facts.rs` retrieves bounded Wikipedia excerpts using configured topic text. Advanced preferences control requests and the overlay checks for intervening activity before displaying a result.

## Drag, idle chatter, and pet packs

- The Wayland drag layer in `src-tauri/src/overlay.c` temporarily accepts input across each output. A lost button release can leave the layer active, so the update loop checks the button state and cancels the drag if the button is up.
- `src-tauri/src/lib.rs` uses one cadence for idle facts and local phrases. Automatic sleep permits a balloon, explicit sleep pauses it, and a failed lookup can fall back to a local phrase.
- `src-tauri/crates/animation/src/lib.rs` plays the yawn once per tired period, then uses drowsy idle or holds the last yawn frame for older packs. It picks the next installed sleep animation at the start of each nap.
- `src-tauri/src/hooks.rs` installs hooks on request from Settings, preserving existing entries and leaving trust review to each agent.

## Releases and completion speech

- `.github/workflows/build-desktop.yml` publishes the updater manifest with a signed AppImage entry and a separate Debian download. `src-tauri/src/updates.rs` reads it anonymously, so a successful authenticated GitHub CLI download alone does not verify desktop access.
- `src-tauri/src/speech.rs` selects completion wording before appending project and reply context. Chatter settings store custom lines by installed pet ID.
