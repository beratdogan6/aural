# Aural

Aural is a lightweight, keyboard-first launcher for Linux that helps you quickly open applications, folders, and files from a single floating search bar.

## Features

- Fast fuzzy search over desktop apps and filesystem entries.
- Keyboard-first UX (`ArrowUp`, `ArrowDown`, `Enter`, `Escape`).
- Click-to-open result rows.
- App/file/folder icons (loaded from common Linux icon themes).
- Transparent, always-on-top launcher window.
- Incremental indexing with live status feedback.

## Platform

Aural currently targets Linux desktop environments and relies on:

- `gtk-launch` for launching `.desktop` applications.
- `xdg-open` for opening files and folders.

## Quick Start

1. Install Rust (stable toolchain).
2. Clone this repository.
3. Run:

```bash
cargo run --release
```

The launcher window opens centered on screen and focuses the search box automatically.

## Usage

- Type to search applications, folders, and files.
- Press `ArrowDown` / `ArrowUp` to move selection.
- Press `Enter` to open the selected result.
- Press `Escape` to close the launcher.
- Clicking outside the focused window also closes it after startup grace period.

## Search Scope

Aural indexes:

- Applications from:
  - `/usr/share/applications`
  - `/usr/local/share/applications`
  - `/var/lib/flatpak/exports/share/applications`
  - `~/.local/share/applications`
  - `~/.local/share/flatpak/exports/share/applications`
- Files and folders from:
  - `~/Desktop`
  - `~/Documents`
  - `~/Downloads`
  - `~/Pictures`
  - `~/Music`
  - `~/Videos`
  - `~`

Default file indexing limits:

- Maximum entries: `20,000`
- Maximum directory depth: `4`

## Development

Run checks:

```bash
cargo check
```

Main files:

- `src/main.rs`: app bootstrap and native window config.
- `src/app.rs`: UI, input handling, rendering, interaction.
- `src/search.rs`: indexing, fuzzy scoring, and activation.

## Limitations

- Linux-only behavior at the moment.
- No built-in global hotkey registration yet (bind launch command in your window manager/desktop settings).

## License

MIT. See `LICENSE`.
