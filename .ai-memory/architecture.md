# Architecture et points de branchement Linux

## Couche OS

```
crates/platform/src/
  types.rs, error.rs, menu_handler.rs, paths.rs   ← neutres, déjà partagés
  windows/                                        ← 65 fichiers, à imiter
  linux/                                          ← à écrire (phase 2)
```

`crates/app/src/platform.rs` route déjà :

```rust
#[cfg(not(windows))] mod unported;   // doublures, encore utilisées par macOS
#[cfg(windows)]      mod windows;
```

Brancher Linux = ajouter `#[cfg(target_os = "linux")] mod linux;` et router `SystemShell`,
`VirtualDrop`, `SharedTexture`, `context_menu`, plus les façades `sys`/`takeover`/`tray`/`http`.

## Facades à réimplémenter (côté app)

`crates/app/src/platform/unported/` liste exactement la surface attendue :

- `shell.rs` → `impl Shell for SystemShell` (6 méthodes sans défaut : `load_places`, `open`,
  `expand_env`, `format_time`, `file_op`, `file_op_settled`).
- `sys.rs` → ~90 fonctions libres (disques, locale, timers, presse-papier, instance résidente,
  priorités, mémoire, montages, vidéo, helper process…).

## Core

`crates/core/src/fs.rs` a déjà un chemin portable `std::fs` + `notify`. Les ajouts Windows sont des
optimisations derrière `#[cfg(windows)]` (`winfs`). Sous Linux il faut :

- `dirsize::allocated_size` → `MetadataExt::blocks() * 512` ;
- `index.rs` : `PrefetchVirtualMemory` → lecture normale (ou `madvise`) ;
- `archive/libarchive.rs` : charge `archiveint.dll` → `libarchive.so.2` ou désactiver le RAR.

## UI

`crates/ui/src/popup.rs` calcule le placement des menus/popups en pixels écran physiques et demande
les moniteurs et le déplacement de la fenêtre popup à `os_popup` :
`win_popup.rs` (Windows) ou `other_popup.rs` (reste, moniteurs vides → popups bloqués dans la
fenêtre). Linux a besoin de sa propre version (ticket #12).

## Index

`crates/indexd` lit le MFT NTFS : vide sous Linux (`#[cfg(windows)]` sur tous les modules, le
binaire sort en succès). La recherche globale utilise le walker de `crates/app/src/global_search.rs`,
indépendant du service.
