#!/usr/bin/env bash
# Fetch the Language packs the desktop packages ship (packaging/language-packs.tsv) into a folder,
# checking each archive's size and SHA-256. The archives are craft-i18n's release assets as
# published, never changed or unpacked here: the app unpacks them into its font store at start-up
# (crates/engine/src/packs/bundled.rs). The German dictionary is GPL, the French one MPL-2.0; each
# archive holds its licence texts (LICENCES/), and the folder gets language-packs-README.txt as
# README.txt, naming the sources.
#
# Usage: packaging/language-packs.sh <dest-dir>
#   DESKWERK_DOCS_LANGUAGE_PACKS_FROM  a folder of already-downloaded archives to copy instead
#                                      (checked the same way), for offline builds
set -euo pipefail

dest="${1:?usage: language-packs.sh <dest-dir>}"
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
list="$here/language-packs.tsv"
base="https://github.com/storytold/craft-i18n/releases/download/language-packs-2/"

hash_of() {
  if command -v sha256sum >/dev/null; then sha256sum "$1" | cut -d' ' -f1
  elif command -v shasum >/dev/null; then shasum -a 256 "$1" | cut -d' ' -f1
  else sha256 -q "$1"; fi
}

size_of() {
  wc -c < "$1" | tr -d '[:space:]'
}

# Whether $1 is the archive with sha256 $2 and size $3.
matches() {
  [[ -f "$1" ]] && [[ "$(size_of "$1")" == "$3" ]] && [[ "$(hash_of "$1")" == "$2" ]]
}

mkdir -p "$dest"
locales=()
while IFS=$'\t' read -r locale sha size; do
  [[ -z "$locale" || "$locale" == \#* ]] && continue
  out="$dest/$locale.tar.zst"
  locales+=("$locale")
  if matches "$out" "$sha" "$size"; then
    continue
  fi
  tmp="$out.part"
  rm -f "$tmp"
  if [[ -n "${DESKWERK_DOCS_LANGUAGE_PACKS_FROM:-}" ]]; then
    cp "$DESKWERK_DOCS_LANGUAGE_PACKS_FROM/$locale.tar.zst" "$tmp"
  else
    curl --proto '=https' -fsSL --retry 5 --retry-all-errors --max-filesize 67108864 -o "$tmp" "$base$locale.tar.zst"
  fi
  if ! matches "$tmp" "$sha" "$size"; then
    echo "error: $locale.tar.zst is not the pinned archive (expected $size bytes, sha256 $sha)" >&2
    rm -f "$tmp"
    exit 1
  fi
  mv "$tmp" "$out"
done < "$list"

cp "$here/language-packs-README.txt" "$dest/README.txt"
echo "language packs: ${locales[*]} in $dest"
