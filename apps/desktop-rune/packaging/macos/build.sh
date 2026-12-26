#!/usr/bin/env bash
# Builds T3 Code.app and a .dmg. Runs on macOS. See ../common.sh for the inputs.
# DATA_HOME is for a Mac that keeps using the Electron app: an absolute folder this app uses instead
# of ~/.t3, so both can be open. It then leaves t3code:// links to that app.
# SIGN_IDENTITY names a Developer ID. Without it the app is signed for this Mac only.
# Notarizing is left to the release job: xcrun notarytool submit, then xcrun stapler staple. Stapling
# changes the files, so make the .zip from the stapled app and write the manifest after it.
source "$(dirname "${BASH_SOURCE[0]}")/../common.sh"
HERE=$ROOT/apps/desktop-rune/packaging/macos

WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
APP="$WORK/dmg/T3 Code.app"
mkdir -p "$APP/Contents/MacOS"
install -m 755 "$BINARY" "$APP/Contents/MacOS/t3code"
# A copy with its own DATA_HOME gets no package type: the published app would drop that setting, so
# this one never replaces itself with it.
stage_resources "$APP/Contents/Resources" "$([[ -n ${DATA_HOME:-} ]] || echo mac)"
sed "s/@VERSION@/$VERSION/" "$HERE/Info.plist" > "$APP/Contents/Info.plist"
if [[ -n ${DATA_HOME:-} ]]; then
  [[ $DATA_HOME == /* ]] || { echo "DATA_HOME must be absolute" >&2; exit 1; }
  plutil -insert LSEnvironment -json '{}' "$APP/Contents/Info.plist"
  plutil -insert LSEnvironment.T3CODE_HOME -string "$DATA_HOME" "$APP/Contents/Info.plist"
  plutil -remove CFBundleURLTypes "$APP/Contents/Info.plist"
fi
plutil -lint "$APP/Contents/Info.plist"

SET=$WORK/icon.iconset
mkdir "$SET"
for size in 16 32 128 256 512; do
  sips -z $size $size "$ICONS-macos-1024.png" --out "$SET/icon_${size}x$size.png" > /dev/null
  sips -z $((size * 2)) $((size * 2)) "$ICONS-macos-1024.png" \
    --out "$SET/icon_${size}x$size@2x.png" > /dev/null
done
iconutil -c icns "$SET" -o "$APP/Contents/Resources/icon.icns"

IDENTITY=${SIGN_IDENTITY:--}
SIGN=(codesign --force --options runtime --sign "$IDENTITY")
if [[ $IDENTITY != - ]]; then SIGN+=(--timestamp); fi
# Inside out: the app's signature covers the programs in it.
find "$APP/Contents/Resources" -type f -print0 | while IFS= read -r -d '' file; do
  if file -b "$file" | grep -q '^Mach-O'; then
    "${SIGN[@]}" --entitlements "$HERE/entitlements.plist" "$file"
  fi
done
"${SIGN[@]}" --entitlements "$HERE/entitlements.plist" "$APP"
codesign --verify --deep --strict "$APP"

ln -s /Applications "$WORK/dmg/Applications"
DMG=$OUT/T3-Code-$VERSION-$ARCH.dmg
hdiutil create -volname "T3 Code $VERSION" -srcfolder "$WORK/dmg" -ov -format UDZO "$DMG"
if [[ $IDENTITY != - ]]; then codesign --sign "$IDENTITY" --timestamp "$DMG"; fi
# The app updates itself from the .zip. People download the .dmg.
ZIP=$OUT/T3-Code-$VERSION-$ARCH.zip
ditto -c -k --sequesterRsrc --keepParent "$APP" "$ZIP"
write_manifest "-mac" "$ZIP" "$DMG"
