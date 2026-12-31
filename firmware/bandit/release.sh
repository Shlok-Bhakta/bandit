#!/usr/bin/env bash
# Builds the dongle firmware, signs it into an update package, and publishes it (with a Chrome
# flasher page) for the app's "Check for update". Usage: ./release.sh "what changed"
# With RELEASE_HOST (config.mk) the signing key lives on that ssh host: it signs there and publishes
# to ~/$RELEASE_DIR/dist, which it serves, and the package comes back to ../dist for `make ota-test`.
# Without it, this machine signs into ../dist (`make serve` serves that over Tailscale).
set -euo pipefail
cd "$(dirname "$0")"

# Run through `make release` (it sets the toolchain paths from config.mk or espup's defaults).
: "${CARGO_HOME:?run this through make release}" "${EXPORT_ESP:?run this through make release}" "${HOST_TARGET:?run this through make release}"
PATH=$CARGO_HOME/bin:$PATH
. "$EXPORT_ESP"

ELF=target/xtensa-esp32s3-espidf/release/bandit
# With BUILD_HOST, make has built on the other machine and passes its bootloader in BOOTLOADER.
if [ -z "${BOOTLOADER:-}" ]; then
  cargo build --release
  BOOTLOADER=$(ls -td target/xtensa-esp32s3-espidf/release/build/esp-idf-sys-*/out | head -1)/build/bootloader/bootloader.bin
fi
WORK=$(mktemp -d "${TMPDIR:-/tmp}/bandit-release.XXXXXX")
trap 'rm -rf "$WORK"' EXIT

espflash save-image --chip esp32s3 --flash-size 8mb --flash-freq 80mhz "$ELF" "$WORK/app.bin"
espflash partition-table --to-binary -o "$WORK/partitions.bin" partitions.csv

mkdir -p ../dist

PACK=../dongle-pack
# Built from its own directory, so this crate's ESP cross-compile config doesn't apply.
(cd "$PACK" && CARGO_TARGET_DIR="$HOST_TARGET" cargo +stable build --release -q)
cp "$HOST_TARGET/release/dongle-pack" "$BOOTLOADER" "$WORK/"
cp "$PACK/vendor/esptool-js-0.7.1.bundle.js" "$WORK/esptool.js"
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)

# Signs what's in $1 into $1/out, then publishes it in $2: the package first and the index last,
# so the app never sees an index without its package. Only the newest release stays.
publish() {
  set -euo pipefail
  local work=$1 dist=$2 file
  "$work/dongle-pack" pack "$work/app.bin" "$work/out" --notes "$3" --version "$4" \
    --bootloader "$work/bootloader.bin" --partitions "$work/partitions.bin" --esptool "$work/esptool.js"
  chmod 644 "$work"/out/*
  cp "$work"/out/*.banditfw "$work"/out/*-flasher.html "$dist/"
  cp "$work/out/latest.json" "$dist/latest.json.new" && mv "$dist/latest.json.new" "$dist/latest.json"
  for file in "$dist"/*.banditfw "$dist"/*-flasher.html; do
    if [ ! -e "$work/out/$(basename "$file")" ]; then rm -f "$file"; fi
  done
}

if [ -n "${RELEASE_HOST:-}" ]; then
  THERE=$(ssh "$RELEASE_HOST" 'mktemp -d')
  trap 'rm -rf "$WORK"; ssh "$RELEASE_HOST" "rm -rf $THERE"' EXIT
  scp -q "$WORK"/* "$RELEASE_HOST:$THERE/"
  { declare -f publish; printf 'publish %q "$HOME"/%q/dist %q %q\n' "$THERE" "${RELEASE_DIR:-Services/bandit-releases}" "${1:-}" "$VERSION"; } | ssh "$RELEASE_HOST" bash
  rm -f ../dist/*.banditfw
  scp -q "$RELEASE_HOST:$THERE/out/*.banditfw" ../dist/
else
  publish "$WORK" ../dist "${1:-}" "$VERSION"
fi
