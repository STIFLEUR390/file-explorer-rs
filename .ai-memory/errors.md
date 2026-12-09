# Erreurs déjà rencontrées

## La toolchain 1.100.0 se réinstalle à chaque commande

Symptômes : `rustc --version` déclenche `syncing channel updates`, puis une cascade de
`could not rename 'component' file ... Directory not empty (os error 39)` et
`failed to install component: 'rust-std-x86_64-pc-windows-msvc', detected conflict`.

Cause : l'installation de la toolchain épinglée était incomplète/corrompue, et
`rust-toolchain.toml` demandait en plus la cible `x86_64-pc-windows-msvc`.

Solution appliquée :

```sh
rustup toolchain uninstall 1.100.0
rustup toolchain install 1.100.0 --profile default --component rustfmt,clippy,rust-src,rust-analyzer
```

et suppression de `targets = ["x86_64-pc-windows-msvc"]` dans `rust-toolchain.toml`.
Contournement d'urgence : `RUSTUP_TOOLCHAIN=stable cargo <cmd>`.

## Le build s'arrête sur « Arke builds for Windows only »

`crates/app/build.rs` émettait `cargo::error` dès que `CARGO_CFG_TARGET_OS != windows`, sauf avec
`ARKE_UNPORTED=1`. La garde est supprimée pour ce fork Linux.

## `cargo check --workspace` échoue sur arke-indexd

`crates/indexd` lit le MFT NTFS. Corrigé : tous ses modules sont `#[cfg(windows)]`, le binaire
`arke-indexd` ne fait rien hors Windows, et il n'est plus dans `default-members`.
