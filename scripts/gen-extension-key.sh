#!/usr/bin/env bash
# Generates a fresh Chromium extension key: prints chromiumKey (base64 SPKI), chromiumId and a proposed geckoId.
# The RSA private key lives only in a pipe between two openssl processes; nothing is written to disk or kept.
# Usage: .claude/scripts/test-run.sh -- scripts/tc.sh scripts/gen-extension-key.sh
set -euo pipefail
set +x
umask 077

readonly RSA_BITS=2048
readonly ID_HEX_LEN=32
readonly GECKO_PREFIX="speedbalancer"

# genpkey streams the private key into pkey, which emits only the public SubjectPublicKeyInfo (DER).
public_spki_b64() {
  openssl genpkey -algorithm RSA -pkeyopt "rsa_keygen_bits:$RSA_BITS" -outform PEM 2>/dev/null \
    | openssl pkey -pubout -outform DER \
    | base64 -w0
}

# Chromium ID: SHA-256 of the DER SPKI, first 32 hex digits, each digit 0-f mapped to a-p.
chromium_id() {
  printf '%s' "$1" | base64 -d | sha256sum | cut -c1-"$ID_HEX_LEN" | tr '0-9a-f' 'a-p'
}

main() {
  local key id
  key="$(public_spki_b64)"
  [ -n "$key" ] || { echo "gen-extension-key: openssl produced no public key" >&2; exit 1; }
  printf '%s' "$key" | base64 -d | openssl pkey -pubin -inform DER -noout 2>/dev/null \
    || { echo "gen-extension-key: generated SPKI does not parse" >&2; exit 1; }
  id="$(chromium_id "$key")"
  [[ "$id" =~ ^[a-p]{32}$ ]] || { echo "gen-extension-key: bad ID '$id'" >&2; exit 1; }
  echo "chromiumKey=$key"
  echo "chromiumId=$id"
  echo "geckoId=$GECKO_PREFIX@$id"
}

main "$@"
