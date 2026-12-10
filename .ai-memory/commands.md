# Commandes utiles

```sh
# Vérification minimale sous Linux
cargo check -p arke-app

# Lancer l'app
cargo run -p arke-app --bin arke   # ou : cargo arke

# Lint du workspace (clippy, -D warnings)
cargo lint

# si rustup se re-synchronise à chaque commande
RUSTUP_TOOLCHAIN=stable cargo check -p arke-app

# Chercher un symbole / une question de code
codegraph explore "<symbole>"

# Bibliothèques système nécessaires (Fedora)
sudo dnf install vulkan-loader-devel wayland-devel libxkbcommon-devel libxkbcommon-x11-devel \
  libX11-devel libxcb-devel fontconfig-devel alsa-lib-devel openssl-devel libzstd-devel

# Debian/Ubuntu (liste de la CI)
sudo apt install libasound2-dev libfontconfig-dev libwayland-dev libxkbcommon-x11-dev \
  libx11-xcb-dev libxcb1-dev libvulkan-dev libssl-dev libzstd-dev pkg-config
```
