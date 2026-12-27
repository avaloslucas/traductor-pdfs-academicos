#!/usr/bin/env bash
set -euo pipefail

# Empaquetador autocontenido y versionado de Traductor PDF a HTML (.AppImage x86_64)
#
# Uso:
#   ./traductor-gui/build_appimage.sh                      # Compila, prueba (--release) y empaqueta la versión de Cargo.toml
#   ./traductor-gui/build_appimage.sh --bump patch         # Incrementa X.Y.Z -> X.Y.(Z+1), compila y empaqueta
#   ./traductor-gui/build_appimage.sh --bump minor         # Incrementa X.Y.Z -> X.(Y+1).0, compila y empaqueta
#   ./traductor-gui/build_appimage.sh --bump major         # Incrementa X.Y.Z -> (X+1).0.0, compila y empaqueta
#   ./traductor-gui/build_appimage.sh --version 1.2.3      # Fija versión explícita, compila y empaqueta
#   ./traductor-gui/build_appimage.sh --rebuild            # Fuerza recompilación Rust --release
#   ./traductor-gui/build_appimage.sh --skip-tests         # Omite cargo test --release
#   ./traductor-gui/build_appimage.sh --clean-cache        # Limpia la caché externa (~/.cache/traductor-pdf-a-html-build)

export PATH="$HOME/.local/bin:$PATH"

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
GUI_DIR="$ROOT_DIR/traductor-gui"
CARGO_TOML="$GUI_DIR/Cargo.toml"
RELEASES_DIR="$GUI_DIR/releases"
ARCH="x86_64"
APP_DISPLAY_NAME="Traductor PDF a HTML"
APP_SLUG="traductor-pdf-a-html"
APP_FILE_PREFIX="Traductor_PDF_a_HTML"

# Caché externa fuera del repositorio: mantiene la carpeta del proyecto 100 % limpia
# mientras reutiliza crates compilados, Python portable y runtime AppImage entre builds.
EXT_CACHE_ROOT="${XDG_CACHE_HOME:-$HOME/.cache}/traductor-pdf-a-html-build"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$EXT_CACHE_ROOT/target}"
BUILD_CACHE="${BUILD_CACHE:-$EXT_CACHE_ROOT/appimage-cache}"
APPDIR="$EXT_CACHE_ROOT/AppDir"

BUMP_KIND=""
SET_VERSION=""
FORCE_REBUILD=0
SKIP_TESTS=0
CLEAN_EXT_CACHE=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --bump)
      BUMP_KIND="${2:-}"
      FORCE_REBUILD=1
      shift 2
      ;;
    --version)
      SET_VERSION="${2:-}"
      FORCE_REBUILD=1
      shift 2
      ;;
    --rebuild)
      FORCE_REBUILD=1
      shift
      ;;
    --skip-tests)
      SKIP_TESTS=1
      shift
      ;;
    --keep-cache)
      # Mantenido por compatibilidad; la caché ahora vive siempre fuera del repo
      shift
      ;;
    --clean-cache)
      CLEAN_EXT_CACHE=1
      shift
      ;;
    -h|--help)
      sed -n '4,15p' "$0"
      exit 0
      ;;
    *)
      echo "Opción desconocida: $1" >&2
      exit 1
      ;;
  esac
done

if [[ "$CLEAN_EXT_CACHE" -eq 1 ]]; then
  echo "==> Limpiando caché externa en $EXT_CACHE_ROOT ..."
  rm -rf "$EXT_CACHE_ROOT"
fi

# Aceleradores opcionales de compilación (mold/lld + sccache)
LINKER_LABEL="ld (default)"
if [[ -z "${CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS:-}" ]]; then
  if command -v ld.mold >/dev/null 2>&1 || command -v mold >/dev/null 2>&1; then
    export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=mold"
    LINKER_LABEL="mold"
  elif command -v ld.lld >/dev/null 2>&1; then
    export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld"
    LINKER_LABEL="lld"
  fi
fi

CACHE_LABEL="target externo"
if [[ -z "${RUSTC_WRAPPER:-}" ]] && command -v sccache >/dev/null 2>&1; then
  if sccache --show-stats >/dev/null 2>&1; then
    export RUSTC_WRAPPER="$(command -v sccache)"
    CACHE_LABEL="target externo + sccache"
  fi
fi

read_cargo_version() {
  sed -nE 's/^version = "([0-9]+\.[0-9]+\.[0-9]+)"/\1/p' "$CARGO_TOML" | head -n 1
}

CUR_VERSION="$(read_cargo_version)"
if [[ -z "$CUR_VERSION" ]]; then
  echo "ERROR: No se pudo leer version desde $CARGO_TOML" >&2
  exit 1
fi

NEW_VERSION="$CUR_VERSION"
if [[ -n "$SET_VERSION" ]]; then
  if [[ ! "$SET_VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    echo "ERROR: Versión inválida '$SET_VERSION' (esperado X.Y.Z)" >&2
    exit 1
  fi
  NEW_VERSION="$SET_VERSION"
elif [[ -n "$BUMP_KIND" ]]; then
  IFS='.' read -r V_MAJ V_MIN V_PAT <<< "$CUR_VERSION"
  case "$BUMP_KIND" in
    major) NEW_VERSION="$((V_MAJ + 1)).0.0" ;;
    minor) NEW_VERSION="${V_MAJ}.$((V_MIN + 1)).0" ;;
    patch) NEW_VERSION="${V_MAJ}.${V_MIN}.$((V_PAT + 1))" ;;
    *)
      echo "ERROR: --bump debe ser patch, minor o major (recibido: $BUMP_KIND)" >&2
      exit 1
      ;;
  esac
fi

if [[ "$NEW_VERSION" != "$CUR_VERSION" ]]; then
  echo "==> Actualizando versión en Cargo.toml: $CUR_VERSION -> $NEW_VERSION"
  sed -i -E "0,/^version = \"[0-9]+\.[0-9]+\.[0-9]+\"/s//version = \"${NEW_VERSION}\"/" "$CARGO_TOML"
fi

VERSION="$NEW_VERSION"
APPIMAGE_NAME="${APP_FILE_PREFIX}-v${VERSION}-${ARCH}.AppImage"
OUT_RELEASE="$RELEASES_DIR/$APPIMAGE_NAME"
OUT_ROOT="$ROOT_DIR/$APPIMAGE_NAME"
OUT_SHA="$RELEASES_DIR/${APPIMAGE_NAME}.sha256"
OUT_MANIFEST="$RELEASES_DIR/build-v${VERSION}.json"

PY_STANDALONE_URL="https://github.com/astral-sh/python-build-standalone/releases/download/20250317/cpython-3.12.9+20250317-x86_64-unknown-linux-gnu-install_only_stripped.tar.gz"
PY_TARBALL="$BUILD_CACHE/python-3.12-standalone.tar.gz"
APPIMAGE_RUNTIME_URL="https://github.com/AppImage/type2-runtime/releases/download/continuous/runtime-x86_64"
APPIMAGE_RUNTIME="$BUILD_CACHE/runtime-x86_64"
PY_ENV_CACHE="$BUILD_CACHE/python-env-cached"

mkdir -p "$BUILD_CACHE" "$CARGO_TARGET_DIR" "$RELEASES_DIR"

echo "==> 1/6 Compilando y probando Rust release (${APP_DISPLAY_NAME} v${VERSION} | linker: ${LINKER_LABEL} | caché: ${CACHE_LABEL})..."
BIN_PATH="$CARGO_TARGET_DIR/release/${APP_SLUG}"
if [[ "$SKIP_TESTS" -eq 0 ]]; then
  (cd "$GUI_DIR" && cargo test --release --offline)
fi
if [[ ! -x "$BIN_PATH" || "$FORCE_REBUILD" -eq 1 ]]; then
  (cd "$GUI_DIR" && cargo build --release --offline)
else
  # Compilación incremental rápida: no-op en ~0.3s si no hubo cambios, recompila en segundos si hubo cambios
  (cd "$GUI_DIR" && cargo build --release --offline)
fi

echo "==> 2/6 Preparando Python 3.12 portable y runtime AppImage..."
# Si existe una .AppImage previa en raíz/releases y falta la caché externa, sembrarla 100 % offline
if [[ ! -x "$PY_ENV_CACHE/bin/python3" || ! -f "$APPIMAGE_RUNTIME" ]]; then
  PREV_APPIMAGE="$(find "$ROOT_DIR" "$RELEASES_DIR" -maxdepth 1 -type f -name "${APP_FILE_PREFIX}-v*.AppImage" 2>/dev/null | head -n 1 || true)"
  if [[ -n "$PREV_APPIMAGE" && -x "$PREV_APPIMAGE" ]]; then
    echo "Sembrando caché offline de Python y runtime desde $(basename "$PREV_APPIMAGE")..."
    PREV_OFF="$("$PREV_APPIMAGE" --appimage-offset 2>/dev/null | tr -d '[:space:]' || true)"
    if [[ "$PREV_OFF" =~ ^[0-9]+$ && "$PREV_OFF" -gt 0 ]]; then
      if [[ ! -f "$APPIMAGE_RUNTIME" ]]; then
        head -c "$PREV_OFF" "$PREV_APPIMAGE" > "$APPIMAGE_RUNTIME.tmp"
        chmod +x "$APPIMAGE_RUNTIME.tmp"
        mv "$APPIMAGE_RUNTIME.tmp" "$APPIMAGE_RUNTIME"
      fi
      if [[ ! -x "$PY_ENV_CACHE/bin/python3" ]]; then
        SEED_TMP="$(mktemp -d)"
        (cd "$SEED_TMP" && "$PREV_APPIMAGE" --appimage-extract usr/python >/dev/null 2>&1) || true
        if [[ -x "$SEED_TMP/squashfs-root/usr/python/bin/python3" ]]; then
          rm -rf "$PY_ENV_CACHE"
          mv "$SEED_TMP/squashfs-root/usr/python" "$PY_ENV_CACHE"
          touch "$PY_TARBALL"
        fi
        rm -rf "$SEED_TMP"
      fi
    fi
  fi
fi

if [[ ! -f "$PY_TARBALL" ]]; then
  curl -fsSL -o "$PY_TARBALL.tmp" "$PY_STANDALONE_URL"
  mv "$PY_TARBALL.tmp" "$PY_TARBALL"
fi

if [[ ! -f "$APPIMAGE_RUNTIME" ]]; then
  curl -fsSL -o "$APPIMAGE_RUNTIME.tmp" "$APPIMAGE_RUNTIME_URL"
  chmod +x "$APPIMAGE_RUNTIME.tmp"
  mv "$APPIMAGE_RUNTIME.tmp" "$APPIMAGE_RUNTIME"
fi

echo "==> 3/6 Construyendo estructura AppDir..."
rm -rf "$APPDIR"
mkdir -p \
  "$APPDIR/usr/bin" \
  "$APPDIR/usr/share/${APP_SLUG}/scripts" \
  "$APPDIR/usr/share/${APP_SLUG}/plantilla" \
  "$APPDIR/usr/share/applications" \
  "$APPDIR/usr/share/icons/hicolor/scalable/apps" \
  "$APPDIR/usr/share/icons/hicolor/256x256/apps"

cp "$BIN_PATH" "$APPDIR/usr/bin/${APP_SLUG}"
chmod +x "$APPDIR/usr/bin/${APP_SLUG}"

if [[ -f "$GUI_DIR/scripts/appimage-setup" ]]; then
  cp "$GUI_DIR/scripts/appimage-setup" "$APPDIR/usr/bin/appimage-setup"
  chmod +x "$APPDIR/usr/bin/appimage-setup"
fi

cp "$ROOT_DIR/_motor/scripts/"*.py "$APPDIR/usr/share/${APP_SLUG}/scripts/"
cp "$ROOT_DIR/_motor/plantilla/academico.css" "$APPDIR/usr/share/${APP_SLUG}/plantilla/"
cp "$ROOT_DIR/_motor/plantilla/app.js" "$APPDIR/usr/share/${APP_SLUG}/plantilla/"

if [[ ! -x "$PY_ENV_CACHE/bin/python3" ]]; then
  echo "==> 4/6 Extrayendo Python portable e instalando PyMuPDF, Pillow y numpy..."
  rm -rf "$PY_ENV_CACHE" "$BUILD_CACHE/python"
  tar -xzf "$PY_TARBALL" -C "$BUILD_CACHE"
  mv "$BUILD_CACHE/python" "$PY_ENV_CACHE"
  PYTHONHOME="$PY_ENV_CACHE" PYTHONNOUSERSITE=1 \
    "$PY_ENV_CACHE/bin/python3" -m pip install --no-cache-dir --upgrade pip
  PYTHONHOME="$PY_ENV_CACHE" PYTHONNOUSERSITE=1 \
    "$PY_ENV_CACHE/bin/python3" -m pip install --no-cache-dir PyMuPDF Pillow numpy
  find "$PY_ENV_CACHE" -type d -name "__pycache__" -exec rm -rf {} + 2>/dev/null || true
  find "$PY_ENV_CACHE" -type d -name "tests" -exec rm -rf {} + 2>/dev/null || true
  rm -rf "$PY_ENV_CACHE/lib/python3.12/test" "$PY_ENV_CACHE/lib/python3.12/idlelib" "$PY_ENV_CACHE/lib/python3.12/tkinter" 2>/dev/null || true
else
  echo "==> 4/6 Reutilizando entorno Python portable ya preparado..."
fi

cp -a "$PY_ENV_CACHE" "$APPDIR/usr/python"

echo "==> 5/6 Instalando AppRun, .desktop (X-AppImage-Version=${VERSION}) e icono..."
cp "$GUI_DIR/assets/${APP_SLUG}.desktop" "$APPDIR/${APP_SLUG}.desktop"
echo "X-AppImage-Version=${VERSION}" >> "$APPDIR/${APP_SLUG}.desktop"
cp "$APPDIR/${APP_SLUG}.desktop" "$APPDIR/usr/share/applications/${APP_SLUG}.desktop"
cp "$GUI_DIR/assets/${APP_SLUG}.svg" "$APPDIR/${APP_SLUG}.svg"
cp "$GUI_DIR/assets/${APP_SLUG}.svg" "$APPDIR/usr/share/icons/hicolor/scalable/apps/${APP_SLUG}.svg"
if [[ -f "$GUI_DIR/assets/${APP_SLUG}.png" ]]; then
  cp "$GUI_DIR/assets/${APP_SLUG}.png" "$APPDIR/${APP_SLUG}.png"
  cp "$GUI_DIR/assets/${APP_SLUG}.png" "$APPDIR/usr/share/icons/hicolor/256x256/apps/${APP_SLUG}.png"
  ln -sf "${APP_SLUG}.png" "$APPDIR/.DirIcon"
else
  ln -sf "${APP_SLUG}.svg" "$APPDIR/.DirIcon"
fi

if command -v desktop-file-validate >/dev/null 2>&1; then
  desktop-file-validate "$APPDIR/${APP_SLUG}.desktop"
fi

cat > "$APPDIR/AppRun" <<EOF
#!/usr/bin/env bash
set -euo pipefail
APPDIR="\$(dirname "\$(readlink -f "\$0")")"
export TRADUCTOR_PYTHON="\$APPDIR/usr/python/bin/python3"
export TRADUCTOR_MOTOR_DIR="\$APPDIR/usr/share/${APP_SLUG}"
export PYTHONHOME="\$APPDIR/usr/python"
export PYTHONNOUSERSITE=1
export PATH="\$APPDIR/usr/bin:\$APPDIR/usr/python/bin:\$PATH"
exec "\$APPDIR/usr/bin/${APP_SLUG}" "\$@"
EOF
chmod +x "$APPDIR/AppRun"

echo "==> 6/6 Empaquetando ${APPIMAGE_NAME} y generando manifiesto/SHA-256..."
SQUASH_TMP="$BUILD_CACHE/appdir.squashfs"
rm -f "$SQUASH_TMP" "$OUT_RELEASE"
mksquashfs "$APPDIR" "$SQUASH_TMP" -root-owned -noappend -comp zstd -Xcompression-level 12 -b 1M -no-progress
cat "$APPIMAGE_RUNTIME" "$SQUASH_TMP" > "$OUT_RELEASE"
chmod +x "$OUT_RELEASE"
rm -f "$SQUASH_TMP"
rm -rf "$APPDIR"

# Conservar únicamente la última .AppImage (limpiando versiones .AppImage anteriores)
find "$RELEASES_DIR" -maxdepth 1 -type f -name "*.AppImage" ! -name "$APPIMAGE_NAME" -delete
rm -f "$ROOT_DIR"/Traductor_*.AppImage
ln -f "$OUT_RELEASE" "$OUT_ROOT"

# Calcular SHA-256 y guardar manifiesto del build
(cd "$RELEASES_DIR" && sha256sum "$APPIMAGE_NAME" > "$(basename "$OUT_SHA")")
SHA256="$(awk '{print $1}' "$OUT_SHA")"
SIZE_BYTES="$(stat -c%s "$OUT_RELEASE")"
SIZE_MB="$(LC_NUMERIC=C awk -v b="$SIZE_BYTES" 'BEGIN {printf "%.1f", b/1048576}')"
BUILD_DATE_UTC="$(date -u +"%Y-%m-%dT%H:%M:%SZ")"
GIT_COMMIT="$(git -C "$ROOT_DIR" rev-parse --short HEAD 2>/dev/null || echo "untracked")"
RUSTC_VER="$(rustc --version 2>/dev/null || echo "unknown")"
PY_VER="$(PYTHONHOME="$PY_ENV_CACHE" PYTHONNOUSERSITE=1 "$PY_ENV_CACHE/bin/python3" -c 'import sys, fitz, PIL, numpy; print(f"Python {sys.version.split()[0]}, PyMuPDF {fitz.__version__}, Pillow {PIL.__version__}, numpy {numpy.__version__}")' 2>/dev/null || echo "unknown")"

cat > "$OUT_MANIFEST" <<EOF
{
  "name": "${APP_DISPLAY_NAME}",
  "version": "${VERSION}",
  "arch": "${ARCH}",
  "filename": "${APPIMAGE_NAME}",
  "sha256": "${SHA256}",
  "size_bytes": ${SIZE_BYTES},
  "size_mb": ${SIZE_MB},
  "built_at_utc": "${BUILD_DATE_UTC}",
  "git_commit": "${GIT_COMMIT}",
  "rustc": "${RUSTC_VER}",
  "embedded_python": "${PY_VER}"
}
EOF

# Regla permanente: garantizar que la carpeta del proyecto quede sin artefactos temporales
rm -rf "$GUI_DIR/target" "$GUI_DIR/build-cache" "$GUI_DIR/AppDir" "$ROOT_DIR/_motor/scripts/__pycache__"

echo "✓ Build versionado completado:"
echo "  - Archivo:     $OUT_RELEASE (${SIZE_MB} MB)"
echo "  - Acceso raíz: $OUT_ROOT (hard link, 0 bytes extra)"
echo "  - Checksum:    $OUT_SHA"
echo "  - Manifiesto:  $OUT_MANIFEST"
echo "  - Caché fast:  $EXT_CACHE_ROOT (fuera del repositorio)"
