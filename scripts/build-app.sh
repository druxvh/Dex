#!/usr/bin/env bash
# Builds the app. Takes the same options as `tauri build`.
#
# Signs it with the certificate from scripts/setup-signing.sh if there is one, so that macOS
# keeps the permissions of the last build.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

name="Dex Local Signing"
if [[ -z "${APPLE_SIGNING_IDENTITY:-}" ]] && command -v security >/dev/null; then
  if security find-certificate -c "$name" >/dev/null 2>&1; then
    export APPLE_SIGNING_IDENTITY="$name"
  else
    echo "No signing certificate: macOS will ask for Dex's permissions again after this build." >&2
    echo "Run scripts/setup-signing.sh once to avoid that." >&2
  fi
fi
exec npx tauri build "$@"
