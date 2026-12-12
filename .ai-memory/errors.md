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

## L'interface se fige puis GNOME propose « Forcer à quitter »

Symptôme : Arke ne répond plus, GNOME affiche « Inconnu ne répond pas », l'utilisateur force à
quitter (SIGKILL, code 137 — pas un OOM, aucun message du noyau).

Cause : `clipboard_has_files()` lançait `wl-paste` depuis le thread UI. Sur un presse-papier vide,
`wl-paste` attend un propriétaire, indéfiniment.

Solution : la réponse entre deux frames vient d'un cache (`has_files()`, `sequence()`), et seul un
thread d'arrière-plan lance le lecteur, avec une échéance de 400 ms puis `kill`.

## Ctrl+Z dit « Rien à restaurer » après une opération

`file_op`, `file_op_undoable` et `file_op_tracked` doivent **toutes** renvoyer l'`Undo` : la
troisième est celle que `explorer/ops.rs` appelle pour renommer, créer, supprimer et déplacer. Une
implémentation qui délègue à `file_op` sans passer l'annulation la perd.

## La corbeille crée un dossier du nom du fichier à la restauration

Dans un `.trashinfo`, `Path=` est le chemin **complet** d'origine (`/home/u/note.txt`), pas son
dossier. `RecycledItem::from` attend le dossier et `name` le nom : découper le chemin.

## Les montages apparaissent en double dans la barre latérale

`/` et `/home` sur btrfs sont deux montages du même périphérique. `fixed_roots` écarte un montage
dont le parent listé est déjà sur le même `source`.

## `rust-lld: unable to find library -lxkbcommon-x11`

`libxkbcommon-x11` (runtime) est installé mais pas `libxkbcommon-x11-devel`, qui fournit la symlink
`.so`. **Résolu sur cette machine** : `sudo dnf install libxkbcommon-x11-devel` ; le build passe
ensuite sans variable d'environnement.

## `cargo deny` : p521 0.14.0 rétrogradé ou « too new »

RUSTSEC-2026-0662 concerne `p521` 0.14.0 (via `russh`). La correction est 0.14.1, mais
`.cargo/config.toml` refuse les versions publiées depuis moins de 7 jours : forcer la montée avec
`CARGO_RESOLVER_INCOMPATIBLE_PUBLISH_AGE=allow cargo update -p p521 --precise 0.14.1`.
Faire de même pour un `serde_derive` rétrogradé (yanked) : `cargo update -p serde`.

