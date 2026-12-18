# Tanuki

Tanuki is a desktop familiar with a keyboard-first command palette and an inbox for Codex, Claude Code, timers, and reminders.

## Install or build

Install the Debian package to add `tanuki` to your PATH and **Tanuki** to the desktop launcher. On other supported Linux distributions, make the AppImage executable and run it.

From this checkout, install Rust, Bun, curl, the Tauri v2 Linux build dependencies, X11 development libraries, and GTK 3 Layer Shell 0.6 or later. The GTK development packages are `libgtk-layer-shell-dev` on Debian-family distributions, `gtk-layer-shell-devel` on Fedora, and `gtk-layer-shell` on Arch.

```sh
bun install --frozen-lockfile
bun run tauri dev
bun run build:linux
cargo test --workspace --manifest-path src-tauri/Cargo.toml
```

Building packages also needs Ayatana AppIndicator development files (such as `libayatana-appindicator3-dev` on Debian and `libayatana-appindicator-gtk3-devel` on Fedora).

Builds write packages under `src-tauri/target/release/bundle/`. For Tauri dependencies, see the [Linux prerequisites](https://v2.tauri.app/start/prerequisites/#linux).

### Windows

Use the x64 NSIS setup executable from the Windows release build. It installs for your current user and uses the Microsoft Edge WebView2 runtime. The pet overlays ordinary desktop windows and borderless fullscreen apps. Exclusive fullscreen and Windows’ secure desktop are outside the overlay’s scope.

On Windows, build from a Developer PowerShell with Rust, Bun, WebView2, and the [Tauri Windows prerequisites](https://v2.tauri.app/start/prerequisites/#windows). Use `bun run tauri dev` for development or `bun run tauri build --bundles nsis` with the updater signing key for a release. The Windows overlay uses the same Assistant manifest format as Linux. A Windows integration must point to a Windows executable.

## Desktop compatibility

The pet uses the compositor’s overlay layer on Wayland when Layer Shell is available, including on Hyprland, Sway, and supported KDE Plasma sessions. On composited X11 sessions, the pet uses a topmost overlay with click-through outside its controls. Fullscreen stacking can depend on the compositor or window manager.

Wayland sessions without Layer Shell can still use the tray and command palette. To open the palette, bind `tanuki palette` in your desktop’s shortcut settings.

## Hyprland shortcut

For a Lua configuration, add the following to your Hyprland config.

```lua
hl.bind("SUPER + SHIFT + T", hl.dsp.exec_cmd("tanuki palette"))
```

For a Hyprlang configuration, use the corresponding bind line.

```ini
bind = SUPER SHIFT, T, exec, tanuki palette
```

Tanuki starts in the system tray. Its menu opens Settings, shows or hides the pet, and quits Tanuki. Choose a theme and tray icon under Settings → Appearance. See more shows the full icon gallery. Configure a StatusNotifier tray in your Hyprland bar, such as Waybar’s `tray` module. Running Tanuki again keeps the existing instance.

The shortcut starts Tanuki if needed. Use Escape to dismiss the palette while leaving Tanuki running. Drag the pet to reposition it or move it to another monitor. Right-click the pet for Settings, Flip sprite, Increase or decrease size, Hide pet, and Quit Tanuki. Open the Commands tab from Settings to use the command palette. Settings lets you choose an output, change size and speed, and enable click-through. Use the shortcut to get back to settings while the pet is hidden or click-through is active. Use `tanuki --background` for session startup with the palette closed. See [Hyprland binds](https://wiki.hypr.land/configuring/core/binds/).

After three idle minutes, the pet yawns and looks tired, playing its yawn once before switching to drowsy idle. After five idle minutes, it falls asleep. Click the pet to wake it. Settings → Pet controls size as a multiplier (1× is 128 logical pixels), horizontal sprite flip, animation speed, the fixed or randomized time before the pet gets tired, and how long it stays tired before sleeping. You can also turn off idle sleep or wake the pet on hover. When the pet yawns, a "Yaawn…" balloon appears.

## App updates

Tanuki checks for updates at startup. When one is available, the visible pet plays its attention animation and points you to the palette's **App** tab. The tab shows the installed version, formatted release notes, and a manual update check. Add release notes to `CHANGELOG.md` under the release version or Unreleased before tagging. The release workflow ships those notes to GitHub and the in-app updater. AppImage installs can download, verify, and install the update from this tab. Debian installs download the package and install it with the system package manager after a PolicyKit authorization prompt, then restart.

The Debian install path uses `pkexec` with `apt-get` (or `dpkg` as a fallback), so the system asks for authorization before installing.

## Commands and agent setup

Hover over the pet, click the command field, then type a command like `cpf` and press Enter. Press Tab to complete a suggested command, or Escape to dismiss the field. Generators such as CPF and CNPJ display formatted values and copy the raw digits. Commands such as `pick tea | coffee` and `say code` show their replies in the speech bubble. All five topics retrieve live content. Code, focus, breaks, and nature use relevant English Wikipedia articles. The jokes topic uses JokeAPI for short programming jokes and puns. Run `say` without a topic to rotate through them. Wikipedia responses name the article in the speech bubble and include a source link in **Advanced**.

In the palette, run `/help` to see every command. Use `/jp <word or phrase>` to look up Japanese through Jisho, or `/jp quiz` followed by `/jp answer 1`, `/jp answer 2`, or `/jp answer 3` for a beginner vocabulary quiz. `/cpf`, `/cnpj`, and `/cep` show punctuated samples and copy digits by default. Add `--formatted` to copy punctuation or `--raw` to show and copy digits only. Use `/cep PR` to pick a ViaCEP record from Curitiba, Paraná. Any Brazilian state abbreviation works. The lookup samples the selected capital, or a random capital when you omit the state. The result shows the street, neighborhood, city, and state, and **Copy** copies only the CEP. Use `/cep --prefix 01310 --formatted` for a synthetic test value without an address, or combine a state with a prefix to filter its lookup results. Use the arrow keys to navigate suggestions, Tab to complete a name, and Enter to run. `/json` formats the clipboard when called without an argument. The result's **Copy** button copies the output. Use `/note` to see numbered notes and `/note-remove 2` to remove note #2. Register custom commands in Settings, for example name `dev-cpf`, executable `dev`, and argument array `["cpf"]`. Typed arguments follow the registered arguments and support shell-style quoting. Tanuki launches the executable directly and caps its combined output at 64 KiB.

Tanuki announces agent updates, timer completions, and reminders in its speech balloon using several phrasings. Settings → Notifications shows when the last Codex event arrived. The test message and agent alerts use the balloon when Show Pet is enabled, with desktop notifications as a fallback when the pet is hidden. Agent completions also appear in the Inbox.

- **Codex**. Merge [hooks/codex.json](hooks/codex.json) into `${CODEX_HOME:-~/.codex}/hooks.json`. Review and trust the definitions in Codex's `/hooks` interface. See [Codex hooks](https://learn.chatgpt.com/docs/hooks).
- **Claude Code**. Merge [hooks/claude.json](hooks/claude.json) into `~/.claude/settings.json`. Inspect enabled hooks with `/hooks`. See [Claude Code hooks](https://code.claude.com/docs/en/hooks).

On Linux packages, use **Advanced → Agent hook setup** or **Settings → Pet → Agent hook setup** to install hooks for either agent. The setup preserves existing entries. For manual setup, preserve any existing hook entries when merging. Use an absolute executable path in the snippets if the agents launch with a different PATH. Hooks exit quietly when Tanuki is closed. Review and answer permission prompts in the originating terminal. Completion balloons show the folder and session title when available. Tanuki looks up Codex titles in the local session index and can use the opening prompt as a fallback label. Completions carrying the same turn ID are combined. Completion balloons and Inbox entries can include a short preview of the final reply when the hook provides it. Completion wording comes from the active pet pack’s `phrases.completion`, with built-in lines for packs that omit it. Control the folder, session name, and reply preview separately in **Advanced → Activity speech**. Set the maximum time messages stay visible under **Advanced → Speech balloon**. Hovering pauses the countdown until the pointer leaves; a queued message still replaces the balloon after its display time. System notifications use the selected folder and session labels.

```sh
tanuki emit task-succeeded --source build --session local-build
```

Scripts can emit `session-start`, `session-end`, `prompt-submitted`, `tool-completed`, `turn-completed`, and `task-succeeded`. The CLI attaches the current directory as the project. Tanuki records `Stop` as **Turn completed**. The inbox, notes, deadlines, and recent session metadata live in your local application data directory. Hooks send project, session, event, and tool identifiers through a private Unix socket. Prompts, transcripts, and tool arguments stay in the agent.

## Advanced speech

Open **Advanced** in the sidebar to control idle phrases, enable Wikipedia facts, set a time range, and choose topics. Idle facts and casual work speech default to a randomized interval of five to ten minutes. Tanuki looks for specific details in the body of English Wikipedia articles and skips lookups that cannot find a suitable sentence. Use `/fact <topic>` for an on-demand lookup. The Advanced page also controls agent event balloons, work phrases, and responses to pokes.

## Pet packs

Open **Pets → Create a pet** for a copyable starter prompt and a builder that turns individual PNG sheets into a pack. **My pets** lets you import packs, preview any animation, switch your active pet, and remove unused custom packs.

To assemble a pack by hand, create a ZIP archive with a `.pet` or `.zip` extension and put `manifest.json` and the sheets at its root. This minimal manifest describes a four-frame, 192 × 40 PNG.

```json
{
  "version": 1,
  "id": "river-tanuki",
  "name": "River Tanuki",
  "animations": {
    "idle": {
      "file": "idle.png",
      "frame_width": 48,
      "frame_height": 40,
      "frames": 4,
      "frame_ms": 200
    }
  }
}
```

Optional animation names are `working`, `attention`, `tired`, `idle_tired`, `sleep`, `sleep-1`, `happy`, `petting`, `play-1`, and `play-2`. Clicking the pet plays `petting` once, or uses `happy` if the pack has no petting animation. Optional play animations run occasionally during awake idle. Tanuki cycles through available sleep variants on successive naps. For older packs without `idle_tired`, Tanuki holds the final yawn frame. Other missing optional animations use idle. Frame dimensions range from 1 to 1024 source pixels, frame counts from 1 to 32, sheet widths up to 32768 pixels (33,554,432 pixels total per sheet), and frame timing from 16 to 5000 ms. Archives may occupy up to 64 MiB, with up to 16 MiB per PNG and 64 MiB total when extracted. Version 1 packs contain the manifest and ordinary PNG assets. Choose **Import pack…** in **Pets**, review the animations, and install the pack. Select **Use this pet** to put it on your desktop.

In **Pets → Create a pet**, enter one Talk-mode thinking phrase per line. A hand-built pack can provide the same lines in the manifest’s optional `phrases.thinking` array. Tanuki uses “Thinking…” when the array is empty.

When asking an AI for pet sprites, request a seamless infinite loop for repeating states. Preview the last-to-first transition at playback speed. During the tired period Tanuki alternates between the tired animation and one to five loops of idle, so make the tired animation loop cleanly and settle back into the idle resting pose.

To replace a custom pet, preview an archive or build a pack from PNG sheets, choose the existing pack under **Replace an installed pet**, and click **Replace pet**. Tanuki keeps the installed ID and immediately refreshes the desktop pet if it is active.

To release, bump the version in `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml`, and `package.json`, run `cargo update -p tanuki --manifest-path src-tauri/Cargo.toml` so `Cargo.lock` matches, then push a matching `v<version>` tag to build and publish the signed Linux AppImage and Debian package. The tag must equal the Tauri and Cargo versions. Releases include the updater manifest and signatures; the CI signs them with the `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` repository secrets. A manually dispatched run builds the artifacts for testing. On launch, Tanuki checks for a newer release once and announces it in the **App** tab. AppImage builds update in place; Debian packages install through PolicyKit; other packages are pointed to the release page.

## Assistant integrations

In **Integrations**, choose a version 1 `assistant-v1` JSON manifest and click **Import**. The integration appears disabled under **Installed integrations**. Expand **Run command** to review the executable and arguments, then click **Enable** to use it in Talk mode. You can also test, disable, or remove it from the list. Tanuki starts in standalone mode when no integration is enabled.

For Orchestrator, start its managed OpenCode Assistant and generate a manifest with the compatible Orchestrator build:

```sh
orch assistant-bridge manifest > orchestrator-tanuki.json
```

In Talk mode, plain text goes to the Assistant and slash commands such as `/uuid` run Tanuki actions. Follow-up prompts queue in order, including while the Assistant is busy or waiting for an approval. Use **Conversation** from the pet’s right-click menu or the palette sidebar to read or copy replies, check delivery, and edit or cancel locally queued messages before dispatch. Tanuki does not retry an unconfirmed submission. Completed replies appear in the palette and the pet balloon. Paste images with Ctrl+V, use ↑ and ↓ to recall recent prompts, and drag the input's resize handle to change its size.

Click the approval balloon to review requests in pet chat, or open **Inbox**. In pet chat, choose **Approve** or **Deny**. Manage workspace-wide **Auto-Approval** in Orchestrator. Tanuki approves or denies individual requests. Use `ask mode <workspace>` to disable it. Use Orchestrator for requests that require a workspace-move choice.

The manifest supplies an executable and fixed arguments. Tanuki passes an operation as one additional argument and uses stdin for request data. `snapshot` accepts an opaque reply cursor and returns the next cursor, completed replies with increasing sequence numbers, activity, and pending approvals. An optional `background_working` flag drives the pet animation while other workers run and leaves the Assistant available for Talk submissions. `submit` accepts prompt text and image data URLs. Approval operations are `approve`, `decline`, `approve-auto` and `ask-mode`. The latter operations accept a request ID or workspace name/ID, as applicable.
