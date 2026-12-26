#!/usr/bin/env bash
# Build c2ly-client (the command for the customer's own terminal) and put it where Tauri's
# bundler takes it from, for the Windows and Linux installers:
#
#   apps/desktop/client-bin.sh && cd apps/desktop && tauri build --config src-tauri/tauri.bundle.conf.json …
#
# The installers then put it beside the app's program (Linux: /usr/bin).
# (That file is not part of the app's usual settings: with it every build, also `cargo
# test`, would ask for the built program.)
set -euo pipefail
here=$(cd "$(dirname "$0")/../.." && pwd)
triple=$(rustc -vV | sed -n "s/^host: //p" | tr -d "\r")
exe=""
case "$triple" in
  *windows*)
    exe=.exe
    # The C runtime goes inside, as Tauri does for the app: not every Windows has it.
    export RUSTFLAGS="${RUSTFLAGS:-} -C target-feature=+crt-static" ;;
esac
cd "$here"
# Its own build folder: the bundler puts its copy where the build would.
CARGO_TARGET_DIR="$here/target/client" cargo build --release --locked -p c2ly-client
mkdir -p apps/desktop/src-tauri/binaries
cp "target/client/release/c2ly-client$exe" "apps/desktop/src-tauri/binaries/c2ly-client-$triple$exe"
echo "apps/desktop/src-tauri/binaries/c2ly-client-$triple$exe"
