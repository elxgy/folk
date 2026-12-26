#!/bin/sh
# User-level install of folk into ~/.local (no root needed).
set -eu
ROOT="${HOME}/.local"
SRC="$(cd "$(dirname "$0")/.." && pwd)"

if [ ! -x "${SRC}/target/release/folk-gui" ]; then
    echo "build first: cargo build --release (in ${SRC})" >&2
    exit 1
fi

mkdir -p "${ROOT}/bin" "${ROOT}/share/applications" \
    "${ROOT}/share/icons/hicolor/128x128/apps" \
    "${ROOT}/share/icons/hicolor/512x512/apps" \
    "${ROOT}/share/icons/hicolor/scalable/apps"
install -m 755 "${SRC}/target/release/folk-gui" "${ROOT}/bin/folk-gui"
install -m 755 "${SRC}/target/release/folk" "${ROOT}/bin/folk"
install -m 644 "${SRC}/packaging/folk.desktop" "${ROOT}/share/applications/folk.desktop"
# The launcher exec's the absolute user-level binary (GUI launchers do not
# always have ~/.local/bin on PATH); the system package keeps `Exec=folk-gui`.
sed -i "s|^Exec=.*|Exec=${ROOT}/bin/folk-gui|" "${ROOT}/share/applications/folk.desktop"
install -m 644 "${SRC}/assets/folk-icon-128.png" "${ROOT}/share/icons/hicolor/128x128/apps/folk.png"
install -m 644 "${SRC}/assets/folk-icon-512.png" "${ROOT}/share/icons/hicolor/512x512/apps/folk.png"
install -m 644 "${SRC}/assets/folk-icon.svg" "${ROOT}/share/icons/hicolor/scalable/apps/folk.svg"

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "${ROOT}/share/applications" || true
fi
echo "installed: ${ROOT}/bin/folk (cli), ${ROOT}/bin/folk-gui (app)"
echo "launch with: folk-gui   (or your app launcher)"
