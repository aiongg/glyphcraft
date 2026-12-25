#!/usr/bin/env bash
# Change the application id everywhere: file names, packaging, the app's window id and docs.
#
#   packaging/set-app-id.sh NEW_ID     e.g. org.example.glyphcraft
#   packaging/set-app-id.sh --check    fail when a tracked file name or file disagrees with env.sh
#
# The id in packaging/env.sh is the current one. Afterwards run packaging/lint.sh and the app's tests,
# and commit. Once a release is out a new id orphans what the old one registered: the desktop entry,
# the Flatpak's data folder, the macOS preferences and privacy permissions.
set -euo pipefail
# shellcheck source=env.sh
. "$(dirname "${BASH_SOURCE[0]}")/env.sh"
cd "$ROOT"

# Ids of this app that are not the current one: reverse-DNS names that start with a common top-level domain and end in
# glyphcraft.
others() {
  local id='\b(ai|app|com|dev|io|net|org)(\.[a-z0-9-]+)+\.glyphcraft\b'
  { git ls-files; git grep -hoE "$id" -- . ':!Cargo.lock'; } | grep -oE "$id" | sort -u \
    | grep -vxF -e "$APP_ID" -e org.example.glyphcraft || true
}

case "${1:-}" in
  --check)
    found="$(others)"
    if [[ -n "$found" ]]; then
      printf 'error: the application id is %s, but these are in use too:\n%s\n' "$APP_ID" "$found" >&2
      exit 1
    fi
    echo "application id: $APP_ID"
    exit 0
    ;;
  "" | -*) sed -n '2,10p' "$0"; exit 2 ;;
esac
NEW="$1"
if ! [[ "$NEW" =~ ^[a-z][a-z0-9]*(\.[a-z][a-z0-9]*)+$ ]]; then
  echo "error: '$NEW' is not a reverse-DNS id (lowercase letters and digits, at least one dot)" >&2
  exit 2
fi

if [[ "$NEW" == "$APP_ID" ]]; then
  echo "application id: already $NEW"
  exit 0
fi

# Without this script, which names an example id and which bash reads as it runs.
git grep -lF "$APP_ID" -- . ':!packaging/set-app-id.sh' | while IFS= read -r f; do
  # Not `sed -i`: its arguments differ between GNU and BSD.
  sed "s/${APP_ID//./\\.}/$NEW/g" "$f" >"$f.new"
  cat "$f.new" >"$f" # keeps the file's mode
  rm "$f.new"
done
git ls-files | { grep -F "$APP_ID" || true; } | while IFS= read -r f; do git mv "$f" "${f//$APP_ID/$NEW}"; done
echo "application id: $APP_ID -> $NEW"
