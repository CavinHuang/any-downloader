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

APPDIR="$STAGE/Anything.Downloader.AppDir"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/anything-downloader" "$APPDIR/usr/share/applications" "$APPDIR/usr/share/icons/hicolor/128x128/apps"

cp "$EXE_PATH" "$APPDIR/usr/bin/anything-downloader"
chmod +x "$APPDIR/usr/bin/anything-downloader"

if [[ "$INCLUDE_SIDECARS" -eq 1 ]]; then
  BIN_DIR="$REPO_ROOT/src-tauri/binaries"
  TRIPLE="x86_64-unknown-linux-gnu"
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
    cp "$SRC" "$APPDIR/usr/bin/$tool"
    chmod +x "$APPDIR/usr/bin/$tool"
  done
fi

cp "$OUT_ABS/anything-downloader-extension.zip" "$APPDIR/usr/share/anything-downloader/anything-downloader-extension.zip"
cp "$NATIVE_DIR/README.md" "$APPDIR/usr/share/anything-downloader/README.md"
for lic in "$REPO_ROOT"/LICENSE*; do
  if [[ -f "$lic" ]]; then
    cp "$lic" "$APPDIR/usr/share/anything-downloader/"
    break
  fi
done

cat > "$APPDIR/anything-downloader.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Anything Downloader
Comment=High-performance multi-threaded download manager
Exec=anything-downloader
Icon=anything-downloader
Categories=Network;FileTransfer;
Terminal=false
EOF
cp "$APPDIR/anything-downloader.desktop" "$APPDIR/usr/share/applications/anything-downloader.desktop"

cp "$REPO_ROOT/src-tauri/icons/128x128.png" "$APPDIR/anything-downloader.png"
cp "$REPO_ROOT/src-tauri/icons/128x128.png" "$APPDIR/usr/share/icons/hicolor/128x128/apps/anything-downloader.png"
ln -sf anything-downloader.png "$APPDIR/.DirIcon"

cat > "$APPDIR/AppRun" <<'EOF'
#!/usr/bin/env bash
HERE="$(dirname "$(readlink -f "$0")")"
export PATH="$HERE/usr/bin:$PATH"
exec "$HERE/usr/bin/anything-downloader" "$@"
EOF
chmod +x "$APPDIR/AppRun"

PORTABLE_TAR="$OUT_ABS/Anything.Downloader_${VERSION}_linux-x64.tar.gz"
PORTABLE_DIR="$STAGE/portable"
mkdir -p "$PORTABLE_DIR"
cp -a "$APPDIR/usr/bin/"* "$PORTABLE_DIR/"
cp "$OUT_ABS/anything-downloader-extension.zip" "$PORTABLE_DIR/"
cp "$NATIVE_DIR/README.md" "$PORTABLE_DIR/"
for lic in "$REPO_ROOT"/LICENSE*; do
  if [[ -f "$lic" ]]; then
    cp "$lic" "$PORTABLE_DIR/"
    break
  fi
done
tar -C "$PORTABLE_DIR" -czf "$PORTABLE_TAR" .

TOOL="${APPIMAGETOOL:-}"
if [[ -z "$TOOL" || ! -f "$TOOL" ]]; then
  TOOL="$STAGE/appimagetool-x86_64.AppImage"
  curl -fsSL --retry 3 -o "$TOOL" "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage"
  chmod +x "$TOOL"
fi
APPIMAGE_PATH="$OUT_ABS/Anything.Downloader_${VERSION}_amd64.AppImage"
ARCH=x86_64 "$TOOL" --appimage-extract-and-run "$APPDIR" "$APPIMAGE_PATH"
chmod +x "$APPIMAGE_PATH"

(
  cd "$OUT_ABS"
  sha256sum \
    "$(basename "$APPIMAGE_PATH")" \
    "$(basename "$PORTABLE_TAR")" \
    anything-downloader-extension.zip > SHA256SUMS.txt
)
ls -lh "$OUT_ABS"
