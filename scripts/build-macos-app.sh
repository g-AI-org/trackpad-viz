#!/usr/bin/env bash
set -euo pipefail

# Build a macOS "Trackpad Viz.app" bundle and optionally archive it as a .zip.
#
# Usage:
#   scripts/build-macos-app.sh <binary_or_arm64_binary> [x86_64_binary] <version> <out_dir>
#
# Examples:
#   scripts/build-macos-app.sh target/release/trackpad-viz 0.1.1 dist
#   scripts/build-macos-app.sh target/aarch64-apple-darwin/release/trackpad-viz \
#                              target/x86_64-apple-darwin/release/trackpad-viz 0.1.1 dist

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"

if [[ $# -eq 3 ]]; then
  BIN_PRIMARY="$1"
  BIN_SECONDARY=""
  VERSION="$2"
  OUT_DIR="$3"
elif [[ $# -eq 4 ]]; then
  BIN_PRIMARY="$1"
  BIN_SECONDARY="$2"
  VERSION="$3"
  OUT_DIR="$4"
else
  echo "Usage: $0 <binary> [second_arch_binary] <version> <out_dir>" >&2
  exit 2
fi

APP_NAME="Trackpad Viz.app"
APP_DIR="${OUT_DIR}/${APP_NAME}"
CONTENTS="${APP_DIR}/Contents"

rm -rf "${APP_DIR}"
mkdir -p "${CONTENTS}/MacOS" "${CONTENTS}/Resources"

if [[ -n "${BIN_SECONDARY}" ]]; then
  lipo -create -output "${CONTENTS}/MacOS/trackpad-viz" "${BIN_PRIMARY}" "${BIN_SECONDARY}"
else
  cp "${BIN_PRIMARY}" "${CONTENTS}/MacOS/trackpad-viz"
fi
chmod 755 "${CONTENTS}/MacOS/trackpad-viz"

sed "s/__VERSION__/${VERSION}/g" "${REPO_ROOT}/packaging/macos/Info.plist" > "${CONTENTS}/Info.plist"
cp "${REPO_ROOT}/packaging/macos/AppIcon.icns" "${CONTENTS}/Resources/AppIcon.icns"
printf 'APPL????' > "${CONTENTS}/PkgInfo"

# Ad-hoc sign the bundle so Apple Silicon and macOS verify a valid bundle signature.
codesign --force --deep --sign - "${APP_DIR}"
codesign --verify --deep --strict "${APP_DIR}"

echo "Built ${APP_DIR}"
