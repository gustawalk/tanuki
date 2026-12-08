# Tanuki changelog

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
