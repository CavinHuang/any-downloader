#!/usr/bin/env bash
set -euo pipefail

OUT_DIR="${1:-dist}"
INCLUDE_SIDECARS=0
shift || true
for arg in "$@"; do
  case "$arg" in
    --include-sidecars) INCLUDE_SIDECARS=1 ;;
    *) echo "unknown argument: $arg" >&2; exit 1 ;;
  esac
done

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
NATIVE_DIR="$REPO_ROOT/native-ui"
VERSION="$(sed -nE 's/^version[[:space:]]*=[[:space:]]*"([^"]+)".*/\1/p' "$NATIVE_DIR/Cargo.toml" | head -n1)"
if [[ -z "$VERSION" ]]; then
  echo "Could not parse version from native-ui/Cargo.toml" >&2
  exit 1
fi

EXE_PATH=""
if [[ -n "${CARGO_TARGET_DIR:-}" && -f "$CARGO_TARGET_DIR/release/anything-downloader" ]]; then
  EXE_PATH="$CARGO_TARGET_DIR/release/anything-downloader"
elif [[ -f "$NATIVE_DIR/target/release/anything-downloader" ]]; then
  EXE_PATH="$NATIVE_DIR/target/release/anything-downloader"
else
  echo "Could not find built anything-downloader binary" >&2
  exit 1
fi

rm -rf "$OUT_DIR"
mkdir -p "$OUT_DIR"
OUT_ABS="$(cd "$OUT_DIR" && pwd)"
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT

EXT_STAGE="$STAGE/anything-downloader-extension"
mkdir -p "$EXT_STAGE"
rsync -a --exclude 'fixtures' "$REPO_ROOT/extension/" "$EXT_STAGE/"
(cd "$EXT_STAGE" && zip -qr "$OUT_ABS/anything-downloader-extension.zip" .)

APP_NAME="Anything Downloader.app"
APP_DIR="$STAGE/$APP_NAME"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"

cp "$EXE_PATH" "$APP_DIR/Contents/MacOS/anything-downloader"
chmod +x "$APP_DIR/Contents/MacOS/anything-downloader"

if [[ "$INCLUDE_SIDECARS" -eq 1 ]]; then
  BIN_DIR="$REPO_ROOT/src-tauri/binaries"
  TRIPLE="aarch64-apple-darwin"
  for tool in yt-dlp deno; do
    SRC="$BIN_DIR/${tool}-${TRIPLE}"
    if [[ ! -f "$SRC" ]]; then
      echo "Required sidecar missing: $SRC" >&2
      exit 1
    fi
    SIZE="$(wc -c < "$SRC")"
    if [[ "$SIZE" -lt 1048576 ]]; then
      echo "Required sidecar unexpectedly small ($SIZE bytes): $SRC" >&2
      exit 1
    fi
    cp "$SRC" "$APP_DIR/Contents/MacOS/$tool"
    chmod +x "$APP_DIR/Contents/MacOS/$tool"
  done
fi

cp "$REPO_ROOT/src-tauri/icons/icon.icns" "$APP_DIR/Contents/Resources/icon.icns"
cp "$OUT_ABS/anything-downloader-extension.zip" "$APP_DIR/Contents/Resources/anything-downloader-extension.zip"
cp "$NATIVE_DIR/README.md" "$APP_DIR/Contents/Resources/README.md"
for lic in "$REPO_ROOT"/LICENSE*; do
  if [[ -f "$lic" ]]; then
    cp "$lic" "$APP_DIR/Contents/Resources/"
    break
  fi
done

cat > "$APP_DIR/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key>
  <string>Anything Downloader</string>
  <key>CFBundleDisplayName</key>
  <string>Anything Downloader</string>
  <key>CFBundleIdentifier</key>
  <string>com.anythingdownloader.app</string>
  <key>CFBundleExecutable</key>
  <string>anything-downloader</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>${VERSION}</string>
  <key>CFBundleVersion</key>
  <string>${VERSION}</string>
  <key>CFBundleIconFile</key>
  <string>icon.icns</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>LSMinimumSystemVersion</key>
  <string>12.0</string>
</dict>
</plist>
EOF

codesign --force --deep --sign - "$APP_DIR"

APP_TAR="$OUT_ABS/Anything.Downloader_aarch64.app.tar.gz"
tar -C "$STAGE" -czf "$APP_TAR" "$APP_NAME"

DMG_STAGE="$STAGE/dmg"
mkdir -p "$DMG_STAGE"
cp -R "$APP_DIR" "$DMG_STAGE/"
ln -s /Applications "$DMG_STAGE/Applications"
DMG_PATH="$OUT_ABS/Anything.Downloader_${VERSION}_aarch64.dmg"
hdiutil create -volname "Anything Downloader" -srcfolder "$DMG_STAGE" -ov -format UDZO "$DMG_PATH"

(
  cd "$OUT_ABS"
  shasum -a 256 \
    "$(basename "$DMG_PATH")" \
    "$(basename "$APP_TAR")" \
    anything-downloader-extension.zip > SHA256SUMS.txt
)
ls -lh "$OUT_ABS"
