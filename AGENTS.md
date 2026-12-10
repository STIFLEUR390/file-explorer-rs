# Arke — portage Linux

Instructions pour les agents qui travaillent sur ce dépôt. Les règles globales de
`~/.config/opencode/AGENTS.md` s'appliquent aussi.

## Le projet

Arke est un gestionnaire de fichiers en Rust + GPUI (le framework UI de Zed), à l'origine
Windows-only. Ce dépôt est la version Linux : on part du même arbre de code et on remplace la
couche système Windows par une couche Linux, sans fork séparé.

- Code d'origine (référence, ne pas modifier) : https://github.com/Koimsurai/Arke
- Branche de travail : `main`
- Version : 0.12.2, edition 2024, toolchain épinglée

### Architecture à respecter

| Crate | Rôle |
|---|---|
| `crates/core` | modèle de répertoire, tri, filtres, archives, vignettes. Déjà portable ; les raccourcis Win32 sont des optimisations derrière `#[cfg(windows)]` |
| `crates/formats` | décodage de formats (Office, PDF…), portable |
| `crates/platform` | couche OS. `src/windows/` = 65 fichiers Windows ; `src/linux/` est le miroir à écrire |
| `crates/app` | UI et glue. `src/platform.rs` route par OS ; `src/platform/unported.rs` = doublures |
| `crates/ui` | design system GPUI (thème, icônes, popups, saisie) |
| `crates/indexd` | service d'index MFT (NTFS only) — ne compile pas sous Linux |
| `crates/notes`, `crates/remote` | notes markdown ; WPD/WebDAV/credentials |

Deux règles qui viennent du code lui-même :

1. Une couture existe déjà : `crates/app/src/platform/unported.rs` fournit des doublures avec les
   mêmes noms que `windows.rs`. Un portage = écrire `linux.rs` **en gardant les signatures**, puis
   router `cfg(target_os = "linux")`. Ne pas supprimer `unported.rs` : il sert encore macOS.
2. `crates/platform` ne dépend jamais de `arke-app` ni de GPUI. Ce dont il a besoin (réglages,
   textes traduits) est passé en paramètre.

## Tableau Kaneo

Tout le plan est suivi dans Kaneo, pas dans des fichiers de plan.

- Instance : https://kaneo.t2ol.org
- Workspace : `Aplix` — id `GAiYlKA3Nr2yEh3Ea40IY0f0tvK4rjQ0`
- Projet : **Arke Linux** — id `unhrs62u9r6077kbsaio1zjy`, slug `AL`
- Colonnes : `to-do`, `in-progress`, `in-review`, `done` (+ `planned`, `archived`)

### Phases

| Ticket | Phase | Sous-tâches | État |
|---|---|---|---|
| #3 | Phase 0 — Débloquer l'environnement Linux | #4–#9 | fait |
| #10 | Phase 1 — Fenêtre GPUI sur Wayland | #11–#15 | fait (#12 reporté : multi-écran) |
| #16 | Phase 2 — SystemShell Linux (MVP) | #17–#31 | fait (#23 reste : tests) |
| #32 | Phase 3 — Intégration au bureau | #33–#38 | backlog |
| #39 | Phase 4 — Fonctions avancées | #40–#44 | backlog |
| #45 | Phase 5 — Packaging et distribution | #46–#50 | backlog |

Périmètre validé : **MVP = phases 0 à 2**. Les phases 3 à 5 ne démarrent qu'une fois le MVP stable.

### Sous-tâches par phase

- **#3** : #4 rust-toolchain.toml · #5 garde build script · #6 toolchain corrompue · #7 indexd hors
  build Linux · #8 libs système · #9 `cargo check` final
- **#10** : #11 core (allocated_size, prefetch, libarchive) · #12 win_popup → moniteurs GPUI · #13
  features wayland+x11 · #14 premier lancement · #15 retirer gpui_windows de arke-ui
- **#16** : #17 places · #18 corbeille freedesktop · #19 open/expand_env/format_time · #20
  file_op_settled · #21 file_op · #22 squelette linux · #23 critères MVP · #24 sys · #25
  watch_drives · #26 recherche globale · #27 volumes/statvfs · #28 instance unique · #29 révéler
  D-Bus · #30 icônes freedesktop · #31 presse-papier
- **#32** : #33 FileManager1 · #34 xdg-open · #35 propriétés POSIX · #36 terminal · #37 corbeille et
  favoris en sidebar · #38 USB udisks2
- **#39** : #40 RAR libarchive · #41 raccourci global portal · #42 mises à jour · #43 tray SNI · #44
  aperçu vidéo
- **#45** : #46 .desktop · #47 .deb · #48 CI Linux · #49 AppImage · #50 Flatpak

## Comment travailler ici

- Une sous-tâche Kaneo = un commit cohérent. La passer `in-progress` en commençant, `done` avec le
  résultat vérifié.
- Lire `.ai-memory/index.md` en début de session quand il existe ; y noter les pièges rencontrés
  (toolchain, libs Vulkan/Wayland, erreurs GPUI).
- Avant de toucher un symbole : `codegraph explore "<symbole>"` (un `.codegraph/` existe).
- Vérification minimale : `cargo check --workspace` sur Linux (passe ; `arke-indexd` est vide hors
  Windows). `cargo test -p arke-platform linux::` couvre la couche OS. `--all-targets` échoue
  encore : la suite de tests d'`arke-app` est écrite pour la couche Windows (voir #23).
- Lancer l'app : `cargo build --bin arke` puis `./target/debug/arke`. Les bibliothèques système
  nécessaires sont listées dans `.ai-memory/commands.md` (`libxkbcommon-x11-devel` incluse).
- Ne pas réintroduire de dépendance à `windows`/`windows-core` hors `#[cfg(windows)]`.

## Ce qui restera en doublure Linux (assumé)

Menus contextuels du shell Windows, prise en main de l'Explorateur (COM), Win+E, jumplist, MFT,
OneDrive/cloud filters, téléphones WPD, élévation UAC, désinstalleur registre, textures Direct3D
partagées pour l'aperçu vidéo, mise à jour auto `.exe`.
