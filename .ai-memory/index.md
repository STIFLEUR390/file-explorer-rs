# Arke — mémoire du projet

Portage Linux d'Arke (Rust + GPUI), ex-Windows-only. Détails du plan et du tableau des tickets :
[`../AGENTS.md`](../AGENTS.md).

## Résumé

- Dépôt : `/home/herold/Projects/rust/file-explorer-rs`, branche `main`.
- Cible : MVP utilisable sous Linux/Wayland (phases 0-2 du tableau Kaneo), alors que l'amont est
  Windows-only.
- Le code Linux se fait par symétrie avec `crates/platform/src/windows/` : mêmes noms, mêmes
  signatures, routage `cfg`.

## Fichiers

- `architecture.md` — les coutures du code, où brancher Linux.
- `errors.md` — erreurs déjà rencontrées et leur solution.
- `commands.md` — commandes utiles.

## Règles à ne pas casser

1. `crates/platform` ne dépend ni de `arke-app` ni de GPUI.
2. `crates/app/src/platform/unported.rs` reste : il sert encore macOS. Linux a son propre
   `platform/linux.rs`.
3. Tout nouveau code spécifique à Windows reste derrière `#[cfg(windows)]` ; sinon le job CI
   « portable crates (linux) » casse.
