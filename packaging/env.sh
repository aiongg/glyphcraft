# shellcheck shell=bash
# Shared setup for the packaging scripts. Source it: `. "$(dirname "$0")/../env.sh"`.
#
# Exports:
#   ROOT                      workspace root
#   APP_ID                    the application id (change it with packaging/set-app-id.sh)
#   VERSION                   [workspace.package] version from Cargo.toml (override: GLYPHCRAFT_VERSION)
#   DIST                      output directory for release artifacts (default: $ROOT/dist/release)
#   REPO                      owner/name on GitHub, for the links in the packages. The release workflow's
#                             own repository; elsewhere the one Cargo.toml names
#   GLYPHCRAFT_BUILD_SHA      git commit, recorded in the macOS Info.plist (GlyphCraftBuildCommit)
#   GLYPHCRAFT_BUILD_COMMIT   the same, compiled into `glyphcraft-cli -v --version`
#   GLYPHCRAFT_BUILD_DATE     UTC build date, YYYY-MM-DD
#   CARGO_TARGET_DIR          cargo's target dir (default: $ROOT/target)

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export ROOT

export APP_ID=ai.storyteller.glyphcraft

# A value of [workspace.package] in the root Cargo.toml, the one place that holds it.
workspace_value() {
  awk -v key="$1" '
    /^\[/ { in_pkg = ($0 == "[workspace.package]") ; next }
    in_pkg && $1 == key { gsub(/[" ]/, "", $3); print $3; exit }
  ' "$ROOT/Cargo.toml"
}

VERSION="${GLYPHCRAFT_VERSION:-$(workspace_value version)}"
if [[ -z "$VERSION" ]]; then
  echo "error: could not read [workspace.package] version from $ROOT/Cargo.toml" >&2
  exit 1
fi
export VERSION

CARGO_REPOSITORY="$(workspace_value repository)"
export REPO="${GITHUB_REPOSITORY:-${CARGO_REPOSITORY#https://github.com/}}"

DIST="${DIST:-$ROOT/dist/release}"
mkdir -p "$DIST"
export DIST

if [[ -z "${GLYPHCRAFT_BUILD_SHA:-}" ]]; then
  GLYPHCRAFT_BUILD_SHA="$(git -C "$ROOT" rev-parse HEAD 2>/dev/null || true)"
fi
export GLYPHCRAFT_BUILD_SHA
export GLYPHCRAFT_BUILD_COMMIT="$GLYPHCRAFT_BUILD_SHA"
export GLYPHCRAFT_BUILD_DATE="${GLYPHCRAFT_BUILD_DATE:-$(date -u +%Y-%m-%d)}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

# Emit a GitHub Actions warning (plain stderr outside Actions).
warn() {
  if [[ -n "${GITHUB_ACTIONS:-}" ]]; then echo "::warning::$*"; else echo "warning: $*" >&2; fi
}

# Copy the readme and every licence text into a package directory. The other arguments are the Rust
# targets the binaries are for: THIRD-PARTY-LICENSES.txt lists the packages compiled into them. The collector runs on this
# machine, so a CARGO_BUILD_TARGET of a cross build does not apply to it.
copy_docs() {
  local dest="$1" f platforms=()
  shift
  for f in "$@"; do platforms+=(--platform "$f"); done
  for f in README.md LICENSE-MIT LICENSE-APACHE LICENSE-W3C.txt NOTICE; do
    cp "$ROOT/$f" "$dest/"
  done
  # Absolute, because the collector runs in $ROOT.
  dest="$(cd "$dest" && pwd)"
  (cd "$ROOT" && env -u CARGO_BUILD_TARGET cargo run --quiet --locked -p glyphcraft-licenses -- \
    "${platforms[@]}" --out "$dest/THIRD-PARTY-LICENSES.txt")
}

# The handbook, as the folder `handbook` in the directory given. Without mdBook the package is made without it, and the app
# shows no way into it.
copy_handbook() {
  if ! command -v mdbook >/dev/null; then
    warn "mdbook is not installed: the package is without the handbook"
    return 0
  fi
  mkdir -p "$1"
  local dest
  dest="$(cd "$1" && pwd)"
  (cd "$ROOT" && env -u CARGO_BUILD_TARGET cargo run --quiet --locked -p glyphcraft-features-check --bin build-handbook -- "$dest")
}

# The fonts for every script, as the folder `fonts` in the directory given: the folder GLYPHCRAFT_FONTS names, as `cargo fonts`
# made it. Without it the app looks for the other scripts among the installed fonts.
copy_fonts() {
  if [ -z "${GLYPHCRAFT_FONTS:-}" ]; then
    warn "GLYPHCRAFT_FONTS is not set: the package is without the fonts for every script"
    return 0
  fi
  if [ ! -f "$GLYPHCRAFT_FONTS/characters.tsv" ]; then
    echo "error: $GLYPHCRAFT_FONTS has no characters.tsv: run cargo fonts $GLYPHCRAFT_FONTS" >&2
    return 1
  fi
  mkdir -p "$1/fonts"
  cp "$GLYPHCRAFT_FONTS"/characters.tsv "$GLYPHCRAFT_FONTS"/LICENSE-*.txt "$1/fonts/"
  cut -f1 "$GLYPHCRAFT_FONTS/characters.tsv" | while IFS= read -r font; do cp "$GLYPHCRAFT_FONTS/$font" "$1/fonts/"; done
}

# The Rust target of this machine.
host_target() { rustc -vV | sed -n 's/^host: //p'; }
