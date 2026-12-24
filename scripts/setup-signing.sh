#!/usr/bin/env bash
# Creates a certificate that signs local builds of Dex, in the login keychain of this Mac.
#
# macOS ties permissions to an app's signature. Without a certificate every build counts as
# another app, and the user has to allow it again. This one is only good for that: other Macs
# do not trust it, so releases still need a certificate from Apple.
set -euo pipefail

name="Dex Local Signing"
keychain="$HOME/Library/Keychains/login.keychain-db"

if security find-certificate -c "$name" "$keychain" >/dev/null 2>&1; then
  echo "\"$name\" already exists. Nothing to do."
  exit 0
fi

umask 077
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT

cat > "$stage/config" <<CONFIG
[req]
distinguished_name = name
x509_extensions = usage
prompt = no
[name]
CN = $name
[usage]
basicConstraints = critical, CA:false
keyUsage = critical, digitalSignature
extendedKeyUsage = critical, codeSigning
CONFIG

# Protects the key only on its way into the keychain, where it can't be exported again.
password="$(/usr/bin/openssl rand -hex 24)"
export password
/usr/bin/openssl req -x509 -newkey rsa:2048 -sha256 -days 3650 -nodes \
  -config "$stage/config" -keyout "$stage/key" -out "$stage/certificate" 2>/dev/null
/usr/bin/openssl pkcs12 -export -name "$name" -passout env:password \
  -inkey "$stage/key" -in "$stage/certificate" -out "$stage/identity.p12"
security import "$stage/identity.p12" -k "$keychain" -P "$password" -x -T /usr/bin/codesign

echo "Created \"$name\". If macOS asks whether codesign may use it, choose Always Allow."
