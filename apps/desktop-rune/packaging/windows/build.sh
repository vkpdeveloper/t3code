#!/usr/bin/env bash
# Builds the Windows installer with `makensis`, on any system. See ../common.sh for the inputs.
# Sign $BINARY before and the installer after. A signed installer needs a new manifest.
source "$(dirname "${BASH_SOURCE[0]}")/../common.sh"
HERE=$ROOT/apps/desktop-rune/packaging/windows

WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
cp "$BINARY" "$WORK/t3code.exe"
cp "$WINDOWS_ICON" "$WORK/icon.ico"
stage_resources "$WORK/resources" nsis

SETUP=$OUT/T3-Code-Rune-$VERSION-$ARCH.exe
makensis -V2 "-DVERSION=$VERSION" "-DVERSION_NUMBERS=${VERSION%%-*}.0" "-DFILES=$WORK" \
  "-DSETUP=$SETUP" "$HERE/installer.nsi"
write_manifest "" "$SETUP"
