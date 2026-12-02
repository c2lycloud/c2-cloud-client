#!/bin/sh
# Copy the desktop app's UI into the extension (media/ui): the extension shows that very
# UI, so the two never drift. Run before packaging.
set -eu
cd "$(dirname "$0")/.."
rm -rf media/ui
mkdir -p media/ui
cp ../desktop/ui/*.html ../desktop/ui/*.js ../desktop/ui/*.css media/ui/
mkdir -p media/ui/vendor && cp ../desktop/ui/vendor/* media/ui/vendor/
rm -f media/ui/stub.js media/ui/demo.js
echo "media/ui: $(ls media/ui | wc -l | tr -d ' ') files"
