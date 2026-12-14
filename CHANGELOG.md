# Tanuki changelog

## [0.4.1]

- Keep desktop pets anchored to the widest artwork across all animations when switching states.
- Improve sprite hit areas, edge placement, drag bounds, and speech-bubble positioning for transparent sprites.
- Expand pet animation guidance with checks for facial likeness, downward gazes, blink transitions, and stationary limb consistency.

## [0.4.0]

- Interrupting a Codex turn clears the pet’s working state. Run Agent hook setup again to add the Interrupt hook to an existing installation.

## [0.3.3]

- Delete custom pets from My pets. Deleting the active pet switches the desktop back to built-in Tanuki.
- Imports with an existing custom pet ID offer to replace the matching pack.
- Refined the starter prompt’s questionnaire, reference handling, and idle animation guidance.
- Fixed Hyprland fullscreen detection when workspace entries have missing IDs.

## [0.3.2]

### Pet packs

- Pet manifests can include character-specific idle, working, and interaction phrases.
- Increased the animation limit to 64 frames per animation.
- Expanded the pet starter prompt with movement, anatomy, lighting consistency, and questionnaire guidance.

### Desktop pet

- Pet size can now reach 5×.
- Corrected size step rounding at right-click menu boundaries.
- Reapply the overlay input region after mapping to restore pointer interaction reliably.
- Added more varied completion phrases and removed character-specific tail references from Tanuki’s idle chatter.
- Improved update failure details and Debian installer detection.


## [0.3.1]

- Pet size and animation speed now format when you leave the field. Pet size accepts increments of 0.1×.

## [0.3.0]

### Commands

- Added `/jp` for Japanese word and phrase lookups through Jisho, with offline entries for common words.
- Added `/jp quiz` and `/jp answer 1|2|3` for a beginner multiple-choice vocabulary quiz.
- `/help` now labels the full command list.

### Pet packs

- Spritesheets can now use up to 32 frames per animation at every frame size, including 1024 × 1024 frames.
- Raised pack limits to 64 MiB per archive, 16 MiB per PNG, and 64 MiB total when extracted.
- Larger sheets decode and validate with lower memory use, and imports show progress while a pack is prepared.
- The starter prompt now asks style-specific questions and explains how to use more frames for smoother animation.

### Desktop pet

- Large sprites are downscaled once when loaded instead of on every frame, improving animation performance.
- Smooth filtering is used for detailed art while pixel art keeps crisp nearest-neighbor edges.
- The right-click menu can increase or decrease the pet size in 0.1× steps.
- Long speech balloons now scroll instead of being cut off.

### Fixes

- Hovered speech balloons stay readable until the pointer leaves, while queued messages still replace them after their display time.
- Speech balloons are suppressed while the pet sleeps.
- Hyprland workspaces without ids no longer prevent fullscreen detection.
- Disabled the embedded developer tools.

### Performance

- Secondary pages load on demand.
- PNG decoding is optimized in development builds.

## [0.2.2]

### Fixes

- The pet starter prompt now requires every frame to stay inside its own cell, preventing detached fragments and neighbouring-frame bleed in generated sheets.

## [0.2.1]

### Fixes

- Speech balloons no longer stay up indefinitely while the pointer hovers over the pet.
- After the base display time, a queued timer, reminder, or agent message replaces the balloon even while hovered.
- Hovering still pauses a balloon briefly as a grace period for finishing the message.
- Unknown theme or tray icon names from a newer version no longer prevent Tanuki from starting.
- An unreadable `state.json` is backed up and replaced with defaults instead of blocking startup.
- AppImage content lookups no longer inherit bundled libraries that broke the system `curl`.
- Aligned the pet size and animation speed fields in Settings.

## [0.2.0]

### App and updates

- Added the **App** tab with the installed version, formatted release notes, update checks, and download progress.
- Tanuki announces available updates with the pet's attention animation and points to the **App** tab.
- AppImage updates are downloaded, verified, and installed in place.
- Debian packages download and install through PolicyKit (`pkexec` with `apt-get` or `dpkg`), then Tanuki restarts.
- The release workflow builds notes from this changelog and publishes the Debian package URL in the updater manifest.

### Desktop pet

- Added click reactions, occasional play animations, and an animated Zzz while sleeping.
- Added drowsy idle after the yawn and rotating sleep variants.
- Added a size multiplier, horizontal sprite flip, and a right-click flip action.
- Added planet, flower, paw, ghost, heart, and acorn tray icons, and refreshed the existing icons and default pet.

### Commands and agents

- Added `/cep` with Brazilian state abbreviations, prefixes, and formatted or raw output.
- `/cpf`, `/cnpj`, and `/cep` now share the `--formatted` and `--raw` options.
- Added Codex and Claude Code hook setup from **Settings** and **Advanced**.
- Agent notifications can show the project folder, session name, and a short final reply preview.
- Duplicate turn metadata is combined and late tool events no longer reopen a completed turn.
- Added a configurable balloon duration and occasional idle phrases.

### Pet packs

- Added the `idle_tired`, `sleep-1`, `petting`, `play-1`, and `play-2` animation states.
- Updated the starter prompt and documentation for the new states.

## [0.1.0]

### First release

- Animated desktop companion with a system tray, pet packs, and a command palette.
- Agent activity balloons and an Inbox for Codex and Claude Code completions.
