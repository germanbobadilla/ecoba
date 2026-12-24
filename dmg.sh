#!/bin/sh
# Builds ecoba.dmg, the file people download to install the app.
set -eu
cd "$(dirname "$0")"
./bundle.sh
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
ditto ecoba.app "$stage/ecoba.app"
ln -s /Applications "$stage/Applications"
hdiutil create -volname ecoba -srcfolder "$stage" -fs HFS+ -format UDZO -ov ecoba.dmg
hdiutil verify ecoba.dmg
echo "Built $PWD/ecoba.dmg"
