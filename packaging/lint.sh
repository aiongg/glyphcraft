#!/usr/bin/env bash
# Quick checks of the release files, without a Rust build: the workflow, the shell scripts, the XML and property lists,
# the desktop entry, the AppStream metadata, the application id and the craft-fonts commit. A tool that is not installed is skipped with a
# warning.
#
#   packaging/lint.sh
set -euo pipefail
# shellcheck source=env.sh
. "$(dirname "${BASH_SOURCE[0]}")/env.sh"
cd "$ROOT"

have() { command -v "$1" >/dev/null || { warn "$1 not found: $2 not checked"; return 1; }; }

if compgen -G ".github/workflows/*.yml" >/dev/null && have actionlint "the workflows"; then actionlint; fi
if have shellcheck "the shell scripts"; then
  # From packaging/, where .shellcheckrc is.
  (cd packaging && shellcheck ./*.sh ./*/*.sh linux/AppRun)
fi
if have xmllint "the XML with its own parser"; then
  xmllint --noout --nonet packaging/windows/*.wxs packaging/macos/*.plist* packaging/linux/*.xml*
elif have python3 "the XML"; then
  for f in packaging/windows/*.wxs packaging/macos/*.plist* packaging/linux/*.xml*; do
    python3 -c 'import sys, xml.dom.minidom; xml.dom.minidom.parse(sys.argv[1])' "$f"
  done
fi
if have desktop-file-validate "the desktop entry"; then desktop-file-validate "packaging/linux/$APP_ID.desktop"; fi
if have appstreamcli "the AppStream metadata"; then
  # appstreamcli goes by the file's name, so the filled-in copy needs its own.
  filled="$CARGO_TARGET_DIR/packaging-lint/$APP_ID.metainfo.xml"
  mkdir -p "$(dirname "$filled")"
  sed -e 's/@VERSION@/0.0.0/' -e 's/@DATE@/2026-01-01/' "packaging/linux/$APP_ID.metainfo.xml.in" >"$filled"
  appstreamcli validate --no-net --explain "$filled"
fi
if have pwsh "the PowerShell scripts"; then
  # shellcheck disable=SC2016
  pwsh -NoProfile -Command '
    foreach ($f in Get-ChildItem packaging/windows/*.ps1) {
      $errors = $null
      [System.Management.Automation.Language.Parser]::ParseFile($f.FullName, [ref]$null, [ref]$errors) | Out-Null
      if ($errors) { $errors | ForEach-Object { Write-Output "$($f.Name): $_" }; exit 1 }
    }'
fi
# A component or upgrade code used twice breaks upgrades.
twice="$(grep -hoE '(UpgradeCode|Guid)="[0-9A-Fa-f-]{36}"' packaging/windows/*.wxs | cut -d'"' -f2 | sort -f | uniq -di)"
if [[ -n "$twice" ]]; then
  echo "error: GUID used twice in packaging/windows: $twice" >&2
  exit 1
fi
workflow=.github/workflows/release.yml
if [[ -f "$workflow" ]] && ! grep -qx " *craft-fonts-ref: $(cat craft-fonts.rev)" "$workflow"; then
  echo "error: craft-fonts-ref in $workflow is not the commit in craft-fonts.rev" >&2
  exit 1
fi
packaging/set-app-id.sh --check
echo "packaging: ok"
