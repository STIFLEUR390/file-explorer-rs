<p align="center"><img src="crates/app/assets/brand/arke.svg" width="96" alt="Arke logo"></p>

<h1 align="center">Arke — Linux port</h1>

<p align="center"><b>A GPU-rendered file explorer, written in Rust, now being brought to Linux.</b><br>
Same code base as <a href="https://github.com/Koimsurai/Arke">Koimsurai/Arke</a>, with the Windows
shell replaced by a Linux one — not a fork with a diverging tree.</p>

<p align="center">
  <img src="https://img.shields.io/badge/Linux-Wayland%20%7C%20X11-c2410c" alt="Linux, Wayland and X11">
  <img src="https://img.shields.io/badge/Rust-2024%20edition-c2410c" alt="Rust 2024 edition">
  <img src="https://img.shields.io/badge/UI-GPUI%20(zed)-c2410c" alt="GPUI">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0-c2410c" alt="AGPL-3.0"></a>
</p>

> [!NOTE]
> This is a work-in-progress port. Upstream Arke targets Windows 10/11 only; the screenshots below
> (and the download tables in the translated READMEs) still describe the upstream Windows build.
> The Linux build runs, lists your `$HOME`, and does real file operations — see
> [Status](#status) for what is still a stand-in.

## Status

The port is tracked in five phases; the MVP is phases 0–2.

| Phase | Scope | State |
| --- | --- | --- |
| 0 | Build the workspace on Linux (toolchain, build script, system libs) | **done** |
| 1 | GPUI window on Wayland/X11, `$HOME` listing, keyboard navigation | **done** |
| 2 | `SystemShell` Linux (places, file ops, trash, clipboard, volumes…) | **in progress** |
| 3 | Desktop integration (FileManager1, xdg-open, POSIX properties, terminal, sidebar) | backlog |
| 4 | Extras (RAR, global shortcut, tray, video preview, updates) | backlog |
| 5 | Packaging (`.desktop`, `.deb`, AppImage, Flatpak, CI) | backlog |

### Working today

- **Window and navigation**: GPUI via `gpui-pre` (wgpu backend), Wayland and X11 features on, system
  UI font, start folder `$HOME`.
- **Places**: Home, `xdg-user-dirs` folders, mounted file systems read from `/proc/self/mounts`,
  freedesktop trash, GTK bookmarks (`~/.config/gtk-3.0/bookmarks`).
- **File operations**: copy, move, rename with per-item progress, cancel and an undo journal;
  `rename(2)` inside a file system, copy-then-delete across them; name conflicts resolved only
  through the settled path.
- **Trash**: freedesktop spec — `~/.local/share/Trash/{files,info}` with URL-encoded `.trashinfo`,
  restore, empty, usage (per-volume `.Trash/$UID` not implemented yet).
- **Clipboard**: text plus file lists in both desktop formats (`text/uri-list`, `x-special/…`).
- **Volumes and details**: `statvfs` free/total for the sidebar, on-disk sizes and access time from
  `MetadataExt`, file system names, local vs network detection.
- **System queries**: `LANG`/`LC_*` locale, local clock, memory use from `/proc/self/statm`, I/O
  priority, `~`/`$VAR`/`${VAR}` expansion, local `YYYY-MM-DD HH:MM` formatting, `xdg-open`.

### Still a stand-in

| What | Replace with |
| --- | --- |
| File and folder icons | freedesktop icon theme + MIME globs (hicolor PNG at minimum) |
| Drive insertion/removal events | `/proc/self/mounts` watching or udisks2 over D-Bus |
| Single instance | Unix socket in `$XDG_RUNTIME_DIR` + `flock`, same JSON protocol |
| “Reveal in file manager” | `org.freedesktop.FileManager1.ShowItems`, fall back to opening the parent |
| Global search roots | `fixed_drive_roots() + $HOME` with the existing walker (no MFT here) |
| Popup monitor placement | GPUI `Display` geometry |
| Windows-only features | shell menu verbs, Explorer takeover, MFT index (`arke-indexd`), tray, auto-update |

## Build and run

You need Rust (the pinned toolchain in `rust-toolchain.toml` is installed by rustup), a Vulkan
driver, and the development packages for Wayland, X11, fontconfig and ALSA.

```bash
# Fedora
sudo dnf install vulkan-loader-devel wayland-devel libxkbcommon-devel libxkbcommon-x11-devel \
  libX11-devel libxcb-devel fontconfig-devel alsa-lib-devel openssl-devel libzstd-devel pkg-config

# Debian / Ubuntu
sudo apt install libasound2-dev libfontconfig-dev libwayland-dev libxkbcommon-x11-dev \
  libx11-xcb-dev libxcb1-dev libvulkan-dev libssl-dev libzstd-dev pkg-config
```

```bash
cargo run -p arke-app --bin arke   # or: cargo arke
cargo check -p arke-app
cargo nextest run -p arke-app   # tests that need no desktop
```

`cargo check --workspace` fails on Linux on purpose: `arke-indexd` is Windows-only (NTFS MFT) and
is out of the workspace's default members.

## Layout

| Crate | Role |
| --- | --- |
| `crates/core` | directory model, sorting, filters, archives, thumbnails — already portable |
| `crates/formats` | Office/PDF format decoding |
| `crates/platform` | OS layer: `src/windows/` (upstream) and `src/linux/` (this port) |
| `crates/app` | UI and glue; `src/platform.rs` routes per OS, `src/platform/linux/` is the shell |
| `crates/ui` | GPUI design system: theme, icons, popups, text input |
| `crates/indexd`, `crates/notes`, `crates/remote` | MFT index service, notes, network places |

Two rules the code keeps: `crates/platform` never depends on `arke-app` or GPUI, and
`crates/app/src/platform/unported.rs` stays — macOS still uses it.

## Upstream

Arke is built on [GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui), the UI
framework of the Zed editor. Search syntax follows [Everything](https://www.voidtools.com/), the look
owes a lot to [Files](https://files.community/), and the tab sidebar is a nod to the Arc browser.
Original project and releases: [Koimsurai/Arke](https://github.com/Koimsurai/Arke). Docs for the
shared features live in [`docs/`](docs/): [architecture](docs/architecture.md),
[search](docs/search.md), [keyboard](docs/keyboard.md), [features](docs/features.md).

## License

[AGPL-3.0](LICENSE). Third-party notices are in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md), the
dependencies' license texts in [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md).
