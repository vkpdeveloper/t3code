#!/usr/bin/env bash
# Builds the optimised app and the server it starts, to run from this checkout:
#   scripts/build-local.sh && target/release/t3code
# It uses the real ~/.t3, like the installed app. Quit the Electron app first, or set T3CODE_HOME
# and T3CODE_RUNE_STATE_DIR to folders of its own.
set -euo pipefail
cd "$(dirname "$0")/.."
(cd ../server && vp pack)
cargo build --release "$@"
mkdir -p target/release/resources/apps
ln -sfn "$PWD/../server" target/release/resources/apps/server
