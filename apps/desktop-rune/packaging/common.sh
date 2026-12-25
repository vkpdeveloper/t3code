# Shared by the three build scripts. Nothing here installs, signs or publishes.
#
# Environment:
#   BINARY    release build of `t3code`, made with T3CODE_VERSION=$VERSION set
#   SERVER    folder with `apps/server/dist/bin.mjs` and its node_modules, `node` (node.exe on
#             Windows) and optionally `resource-monitor/t3-resource-monitor`
#   VERSION   1.2.3, or 1.2.3-nightly.20261225.1
#   ARCH      x64 or arm64
#   OUT       output folder
#   T3CODE_DESKTOP_UPDATE_REPOSITORY   owner/repo to update from. Without it updates stay off.
#
# People see "T3 Code". The IDs and update files keep `rune`: installed copies are found by them.
# The packages share the Electron app's file names, so a release can hold only one of the two.

set -euo pipefail

: "${BINARY:?}" "${SERVER:?}" "${VERSION:?}" "${ARCH:?}" "${OUT:?}"
[[ $VERSION =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]] || { echo "bad VERSION" >&2; exit 1; }
[[ $ARCH == x64 || $ARCH == arm64 ]] || { echo "ARCH is x64 or arm64" >&2; exit 1; }
[[ -f $BINARY ]] || { echo "no program at $BINARY" >&2; exit 1; }
[[ -f $SERVER/apps/server/dist/bin.mjs ]] || { echo "no server in $SERVER" >&2; exit 1; }

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)

TRACK=rune
ICONS=$ROOT/assets/prod/black
WINDOWS_ICON=$ROOT/assets/prod/t3-black-windows.ico
if [[ $VERSION =~ -nightly\.[0-9]{8}\.[0-9]+$ ]]; then
  TRACK=rune-nightly
  ICONS=$ROOT/assets/nightly/nightly
  WINDOWS_ICON=$ROOT/assets/nightly/nightly-windows.ico
fi

# stage_resources <folder> [package type]: what the app looks for beside its program.
stage_resources() {
  mkdir -p "$1"
  cp -R "$SERVER/." "$1/"
  # The app reads this to know which package can replace it.
  if [[ -n ${2:-} ]]; then printf '%s\n' "$2" > "$1/package-type"; fi
  local repository=${T3CODE_DESKTOP_UPDATE_REPOSITORY:-}
  if [[ -n $repository ]]; then
    [[ $repository =~ ^[^/]+/[^/]+$ ]] || { echo "bad update repository" >&2; exit 1; }
    # `channel` keeps this app away from the Electron app's latest*.yml.
    printf 'provider: github\nowner: %s\nrepo: %s\nchannel: rune\n' \
      "${repository%/*}" "${repository#*/}" > "$1/app-update.yml"
  fi
}

# write_manifest <suffix> <file>...: the update manifest to upload next to the files.
# macOS and Windows have one name for both processors: join the two `files` lists first.
write_manifest() {
  local manifest=$OUT/$TRACK$1.yml file
  shift
  {
    printf 'version: %s\nfiles:\n' "$VERSION"
    for file in "$@"; do
      printf '  - url: %s\n    sha512: %s\n    size: %s\n' "$(basename "$file")" \
        "$(openssl dgst -sha512 -binary "$file" | openssl base64 -A)" "$(wc -c < "$file" | tr -d ' ')"
    done
    printf "releaseDate: '%s'\n" "$(date -u +%Y-%m-%dT%H:%M:%S.000Z)"
  } > "$manifest"
  echo "$manifest"
}
