#!/bin/sh
# Cargo's runner on macOS (`.cargo/config.toml`). `npm run tauri dev` starts Pitwall through
# `cargo run`, which hands the binary to this script first.
#
# The linker signs a debug build ad hoc, its identity a hash of its own bytes, so the Keychain
# takes every build for a new app: Posta's items asked for the login password again after each
# rebuild, "Always Allow" or not. Signed here with the Developer ID and the identifier the
# releases carry (`src-tauri/tauri.conf.json`), a dev build is the same app to the Keychain as the
# installed one, and what one may read the other reads unasked.
#
# Tests, other binaries and a Mac without that certificate run as they are; a build signed already
# is not signed again, and one that can't be signed runs unsigned.

bin="$1"
case "$bin" in
  target/debug/pitwall | */target/debug/pitwall) ;;
  *) exec "$@" ;;
esac

conf="$(dirname "$0")/../src-tauri/tauri.conf.json"
identity=$(sed -n 's/.*"signingIdentity": *"\([^"]*\)".*/\1/p' "$conf" | head -n 1)
id=$(sed -n 's/^  "identifier": *"\([^"]*\)".*/\1/p' "$conf" | head -n 1)
team=$(printf '%s' "$identity" | sed -n 's/.*(\([A-Z0-9]*\))$/\1/p')
requirement="identifier \"$id\" and anchor apple generic and certificate leaf[subject.OU] = \"$team\""

if [ -n "$identity" ] && [ -n "$id" ] && [ -n "$team" ] \
  && security find-identity -v -p codesigning 2>/dev/null | grep -qF "\"$identity\"" \
  && ! codesign --verify -R="$requirement" "$bin" 2>/dev/null; then
  codesign --force --sign "$identity" --identifier "$id" --timestamp=none "$bin" 2>/dev/null \
    || echo "tools/dev-sign.sh: $bin could not be signed; the Keychain will ask for Posta's items again" >&2
fi

exec "$@"
