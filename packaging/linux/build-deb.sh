#!/usr/bin/env bash
# Builds dist/arke_<version>_<arch>.deb from target/release/arke (or $ARKE_BIN).
# Usage: packaging/linux/build-deb.sh
set -euo pipefail

root=$(cd "$(dirname "$0")/../.." && pwd)
version=${ARKE_VERSION:-$(awk '/^\[workspace.package\]/{f=1} f && /^version = /{gsub(/"/, "", $3); print $3; exit}' "$root/Cargo.toml")}
arch=${ARCH:-$(dpkg --print-architecture)}
bin=${ARKE_BIN:-$root/target/release/arke}
out=${OUT_DIR:-$root/dist}

if [[ ! -x "$bin" ]]; then
    echo "missing binary: $bin (build it first with: cargo build --release -p arke-app --bin arke)" >&2
    exit 1
fi

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT

install -d "$stage/DEBIAN" \
    "$stage/usr/bin" \
    "$stage/usr/share/applications" \
    "$stage/usr/share/icons/hicolor" \
    "$stage/usr/share/doc/arke"

install -m 0755 "$bin" "$stage/usr/bin/arke"
install -m 0644 "$root/packaging/linux/arke.desktop" "$stage/usr/share/applications/arke.desktop"
cp -a "$root/packaging/linux/hicolor/." "$stage/usr/share/icons/hicolor/"
install -m 0644 "$root/LICENSE" "$stage/usr/share/doc/arke/copyright"
install -m 0644 "$root/THIRD_PARTY_NOTICES.md" "$stage/usr/share/doc/arke/THIRD_PARTY_NOTICES.md"

installed_size=$(du -sk "$stage/usr" | cut -f 1)
cat > "$stage/DEBIAN/control" <<EOF
Package: arke
Version: ${version}-1
Section: utils
Priority: optional
Architecture: ${arch}
Installed-Size: ${installed_size}
Depends: libc6, libgcc-s1, libasound2 | libasound2t64, libfontconfig1, libfreetype6, libwayland-client0, libwayland-cursor0, libxkbcommon0, libxkbcommon-x11-0, libx11-6, libx11-xcb1, libxcb1, libvulkan1, libssl3 | libssl3t64, libzstd1
Maintainer: Arke Linux port <noreply@arke.invalid>
Homepage: https://github.com/STIFLEUR390/file-explorer-rs
Description: GPU-rendered file explorer
 Arke is a file manager built with Rust and GPUI. This package contains the Linux
 port: navigation, file operations, freedesktop trash, places, icons and search.
EOF

mkdir -p "$out"
deb="$out/arke_${version}_${arch}.deb"
dpkg-deb --root-owner-group --build "$stage" "$deb" >/dev/null
echo "$deb"
