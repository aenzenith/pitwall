#!/usr/bin/env bash
# The last step of a release, run by release.yml and release-macos.yml, one at a time per tag:
# attaches the macOS files handed to it, and once the release holds every platform's files writes
# latest.json and publishes it. Until then the release stays the draft release-please cut, so the
# site, Homebrew and the installed apps go on with the last whole one.
#
#   TAG=v1.2.3 GH_REPO=owner/repo finish.sh [folder with the macOS files]
#
# Two builds may bring the macOS files (an arm64 machine's and an Intel one's): the first one's
# stay, all of them, since the signature and Homebrew's checksum are of that very build.
# FORCE_MACOS=true puts them in anew, for a release built again by hand.
set -euo pipefail
shopt -s nullglob

: "${TAG:?}" "${GH_REPO:?}"
macos="${1:-}"
version="${TAG#v}"

macos_files=("Pitwall_${version}_aarch64.dmg" Pitwall_aarch64.app.tar.gz Pitwall_aarch64.app.tar.gz.sig)
other_files=(
  "Pitwall_${version}_x64-setup.exe" "Pitwall_${version}_x64-setup.exe.sig"
  "Pitwall_${version}_x64_en-US.msi" "Pitwall_${version}_x64_en-US.msi.sig"
  "Pitwall_${version}_amd64.AppImage" "Pitwall_${version}_amd64.AppImage.sig"
  "Pitwall_${version}_amd64.deb" "Pitwall_${version}_amd64.deb.sig"
)

# Those of the names given that the release doesn't hold whole.
missing() {
  local assets name
  assets="$(gh release view "$TAG" --json assets --jq '.assets[] | select(.state == "uploaded") | .name')"
  for name in "$@"; do
    grep -qxF -- "$name" <<<"$assets" || echo "$name"
  done
}

draft="$(gh release view "$TAG" --json isDraft --jq .isDraft)"

files=()
[ -z "$macos" ] || files=("$macos"/*)
if [ "${#files[@]}" -gt 0 ]; then
  lacking="$(missing "${macos_files[@]}")"
  if [ -n "$lacking" ] || [ "${FORCE_MACOS:-}" = true ]; then
    gh release upload "$TAG" "${files[@]}" --clobber
  else
    echo "::notice::$TAG has its macOS files already: these are not attached."
    [ "$draft" = true ] || exit 0
  fi
fi

lacking="$(missing "${macos_files[@]}" "${other_files[@]}")"
if [ -n "$lacking" ]; then
  echo "::warning::$TAG is not whole yet, so it isn't published and its latest.json isn't written. Missing: ${lacking//$'\n'/, }"
  exit 0
fi

# What the installed apps ask for (`plugins.updater.endpoints` in tauri.conf.json): the version
# and, per system and installer, where its update is and its signature.
work="$(mktemp -d)"
gh release download "$TAG" --pattern '*.sig' --dir "$work"
base="https://github.com/$GH_REPO/releases/download/$TAG"
platforms='{}'
add() {
  platforms="$(jq --arg key "$1" --arg url "$base/$2" --arg signature "$(cat "$work/$2.sig")" \
    '. + {($key): {signature: $signature, url: $url}}' <<<"$platforms")"
}
add darwin-aarch64 Pitwall_aarch64.app.tar.gz
# The plain key is what a build that doesn't know its installer asks for.
add windows-x86_64 "Pitwall_${version}_x64-setup.exe"
add windows-x86_64-nsis "Pitwall_${version}_x64-setup.exe"
add windows-x86_64-msi "Pitwall_${version}_x64_en-US.msi"
add linux-x86_64 "Pitwall_${version}_amd64.AppImage"
add linux-x86_64-appimage "Pitwall_${version}_amd64.AppImage"
add linux-x86_64-deb "Pitwall_${version}_amd64.deb"

jq -n --arg version "$version" --arg date "$(date -u +%Y-%m-%dT%H:%M:%SZ)" --argjson platforms "$platforms" \
  '{version: $version, pub_date: $date, platforms: $platforms}' >"$work/latest.json"
cat "$work/latest.json"
gh release upload "$TAG" "$work/latest.json" --clobber

[ "$draft" = true ] || exit 0

# A release that waited long may come after a newer one: it doesn't take its place as the latest.
published="$(gh release list --limit 100 --exclude-drafts --exclude-pre-releases --json tagName --jq '.[].tagName')"
newest="$(printf '%s\n%s\n' "$published" "$TAG" | grep -E '^v[0-9]+\.[0-9]+\.[0-9]+$' | sort -V | tail -1)"
latest=false
[ "$newest" != "$TAG" ] || latest=true
gh release edit "$TAG" --draft=false --latest="$latest"
echo "::notice::$TAG is out on every platform (latest: $latest)."
