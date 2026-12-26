#!/bin/sh
set -eu
ROOT="${HOME}/.local"
rm -f "${ROOT}/bin/folk" "${ROOT}/bin/folk-gui"
rm -f "${ROOT}/share/applications/folk.desktop"
rm -f "${ROOT}/share/icons/hicolor/128x128/apps/folk.png"
rm -f "${ROOT}/share/icons/hicolor/512x512/apps/folk.png"
rm -f "${ROOT}/share/icons/hicolor/scalable/apps/folk.svg"
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "${ROOT}/share/applications" || true
fi
echo "folk removed from ${ROOT}"