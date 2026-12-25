#!/usr/bin/env bash
# Check the macOS release artifacts exactly as users download them:
#
#   $DIST/glyphcraft-<version>-macos-<arch>.dmg   signed, notarized, ticket stapled; the GlyphCraft.app
#                                                inside is Developer ID signed with the hardened
#                                                runtime, timestamped, and carries its own ticket
#   $DIST/glyphcraft-cli-<version>-macos-<arch>.zip   glyphcraft-cli, signed the same way and notarized
#
# Usage: packaging/macos/verify.sh [--arch universal|aarch64|x86_64]
#
# With a real signing identity and notarization credentials in the environment (the same
# MACOS_SIGN_IDENTITY / APPLE_ID / APPLE_PASSWORD / APPLE_TEAM_ID that package.sh uses), every
# check is strict and a failure exits non-zero. Without them (local ad-hoc builds, or a release run
# whose secrets are missing) only the signatures' integrity is checked and the rest is a warning,
# matching package.sh. Nothing here reads or prints a secret's value; it only tests whether one is set.
set -euo pipefail
# shellcheck source=../env.sh
. "$(dirname "${BASH_SOURCE[0]}")/../env.sh"

ARCH=universal
while [[ $# -gt 0 ]]; do
  case "$1" in
    --arch) ARCH="$2"; shift 2 ;;
    -h | --help) sed -n '2,15p' "$0"; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
case "$ARCH" in
  universal) WANT_ARCHS="x86_64 arm64" ;;
  aarch64) WANT_ARCHS="arm64" ;;
  x86_64) WANT_ARCHS="x86_64" ;;
  *) echo "unknown --arch $ARCH" >&2; exit 2 ;;
esac

DMG="$DIST/glyphcraft-$VERSION-macos-$ARCH.dmg"
CLI_ZIP="$DIST/glyphcraft-cli-$VERSION-macos-$ARCH.zip"
IDENTITY="${MACOS_SIGN_IDENTITY:--}"
STRICT=0
if [[ "$IDENTITY" != "-" ]] && [[ -n "${APPLE_ID:-}" ]] && [[ -n "${APPLE_PASSWORD:-}" ]] && [[ -n "${APPLE_TEAM_ID:-}" ]]; then
  STRICT=1
fi

FAILED=0
fail() {
  if [[ "$STRICT" = 1 ]]; then
    echo "error: $*" >&2
    FAILED=1
  else
    warn "$* (expected without signing secrets)"
  fi
}

# spctl's online ticket lookup can lag a few seconds behind notarytool's "Accepted".
assess() {
  local out attempt tries=1
  [[ "$STRICT" = 1 ]] && tries=5
  for attempt in $(seq "$tries"); do
    if out="$(spctl "$@" 2>&1)"; then
      printf '%s\n' "$out"
      return 0
    fi
    [[ "$attempt" = "$tries" ]] || sleep 10
  done
  printf '%s\n' "$out"
  return 1
}

# `stapler validate` asks Apple's CloudKit service too, which sometimes drops the connection
# (error 68) though the ticket is there.
validate_staple() {
  local target="$1" attempt
  for attempt in 1 2 3 4 5; do
    xcrun stapler validate "$target" && return 0
    [[ "$attempt" = 5 ]] || sleep $((attempt * 20))
  done
  return 1
}

for f in "$DMG" "$CLI_ZIP"; do
  if [[ ! -f "$f" ]]; then
    echo "error: missing $f" >&2
    exit 1
  fi
done

WORK="$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/glyphcraft-verify.XXXXXX")"
MOUNT="$WORK/dmg"
cleanup() {
  hdiutil detach "$MOUNT" -quiet >/dev/null 2>&1 || true
  rm -rf "$WORK"
}
trap cleanup EXIT

# ---- DMG ---------------------------------------------------------------------------------------
echo "==> $(basename "$DMG")"
# Integrity first: this must hold even for ad-hoc builds.
codesign --verify --strict --verbose=2 "$DMG"
if [[ "$STRICT" = 1 ]]; then
  validate_staple "$DMG" || fail "no notarization ticket stapled to the DMG"
  assess --assess --type open --context context:primary-signature -vv "$DMG" \
    || fail "Gatekeeper rejects the DMG"
fi

# ---- GlyphCraft.app inside the DMG --------------------------------------------------------------
mkdir -p "$MOUNT"
hdiutil attach -nobrowse -readonly -mountpoint "$MOUNT" "$DMG" >/dev/null
APP="$MOUNT/GlyphCraft.app"
BIN="$APP/Contents/MacOS/GlyphCraft"
if [[ ! -x "$BIN" ]]; then
  echo "error: $(basename "$DMG") has no GlyphCraft.app/Contents/MacOS/GlyphCraft" >&2
  exit 1
fi

# Fails unless the program $1 has every architecture this artifact is for.
check_archs() {
  local archs a
  archs="$(lipo -archs "$1")"
  for a in $WANT_ARCHS; do
    case " $archs " in
      *" $a "*) ;;
      *) echo "error: $(basename "$1") lacks $a (has: $archs)" >&2; exit 1 ;;
    esac
  done
}

# Checks the signature of the app or program $1: Developer ID, hardened runtime, timestamp, team.
check_signature() {
  local name details
  name="$(basename "$1")"
  details="$(codesign -d --verbose=2 "$1" 2>&1)"
  printf '%s\n' "$details" | grep -E '^(Identifier|Format|CodeDirectory|Authority|Timestamp|TeamIdentifier)[= ]' || true
  printf '%s\n' "$details" | grep -Eq '^CodeDirectory .*flags=0x[0-9a-f]+\([^)]*runtime' \
    || fail "$name is not signed with the hardened runtime"
  printf '%s\n' "$details" | grep -q '^Authority=Developer ID Application:' \
    || fail "$name is not signed with a Developer ID Application identity"
  printf '%s\n' "$details" | grep -q '^Timestamp=' \
    || fail "$name signature has no secure timestamp"
  if [[ -n "${APPLE_TEAM_ID:-}" ]]; then
    printf '%s\n' "$details" | grep -qx "TeamIdentifier=$APPLE_TEAM_ID" \
      || fail "$name is signed by a different team"
  fi
}

APP_CLI="$APP/Contents/MacOS/glyphcraft-cli"
if [[ ! -x "$APP_CLI" ]]; then
  echo "error: GlyphCraft.app has no Contents/MacOS/glyphcraft-cli" >&2
  exit 1
fi
check_archs "$BIN"
check_archs "$APP_CLI"
codesign --verify --strict --deep --verbose=2 "$APP"
check_signature "$APP"
check_signature "$APP_CLI"
"$APP_CLI" --version
if [[ "$STRICT" = 1 ]]; then
  validate_staple "$APP" || fail "no notarization ticket stapled to GlyphCraft.app"
  if gk="$(assess --assess --type execute -vv "$APP")"; then
    printf '%s\n' "$gk"
    printf '%s\n' "$gk" | grep -q 'source=Notarized Developer ID' \
      || fail "Gatekeeper accepts GlyphCraft.app but not as notarized"
  else
    printf '%s\n' "$gk"
    fail "Gatekeeper rejects GlyphCraft.app (not notarized?)"
  fi
fi

# ---- glyphcraft-cli ----------------------------------------------------------------------------
echo "==> $(basename "$CLI_ZIP")"
ditto -x -k "$CLI_ZIP" "$WORK/cli"
CLI="$WORK/cli/$(basename "$CLI_ZIP" .zip)/glyphcraft-cli"
if [[ ! -x "$CLI" ]]; then
  echo "error: $(basename "$CLI_ZIP") has no glyphcraft-cli" >&2
  exit 1
fi
check_archs "$CLI"
codesign --verify --strict --verbose=2 "$CLI"
check_signature "$CLI"
if [[ "$STRICT" = 1 ]]; then
  # An executable outside a bundle has no stapled ticket, so this asks Apple.
  codesign --verify --strict --check-notarization --verbose=2 "$CLI" || fail "glyphcraft-cli is not notarized"
fi
"$CLI" --version

if [[ "$FAILED" != 0 ]]; then
  echo "error: macOS artifacts failed verification" >&2
  exit 1
fi

if [[ "$STRICT" = 1 ]]; then
  result="signed (Developer ID, hardened runtime), notarized; DMG and app stapled"
else
  result="signature intact; Developer ID and notarization not required (no signing secrets)"
fi
echo "==> verified: $result"
if [[ -n "${GITHUB_STEP_SUMMARY:-}" ]]; then
  echo "- macOS \`$(basename "$DMG")\` and \`$(basename "$CLI_ZIP")\`: $result" >>"$GITHUB_STEP_SUMMARY"
fi
