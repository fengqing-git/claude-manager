#!/usr/bin/env bash
# Keeps Claude Manager listed once in Spotlight and Launch Services. Build output lives in a
# ".noindex" folder, which Spotlight skips. App copies moved aside (into the Trash) are
# forgotten, because Launch Services follows a moved bundle and keeps listing it.
# Usage: app-registry.sh unindex <folder> | forget <app>... | register <app>
set -euo pipefail

lsregister=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister
usage="usage: app-registry.sh unindex <folder> | forget <app>... | register <app>"

case "${1:-}" in
  unindex)
    # <folder> becomes a link to <folder>.noindex, so tools writing to <folder> keep working.
    folder="${2:?$usage}"
    hidden="$folder.noindex"
    [[ -L $folder ]] && exit 0
    if [[ -d $folder ]]; then
      if [[ -e $hidden ]]; then rm -rf "$folder"; else mv "$folder" "$hidden"; fi
    fi
    mkdir -p "$hidden"
    ln -s "$(basename "$hidden")" "$folder"
    # Only after the move: Launch Services follows a bundle that moves while it is listed.
    find "$hidden" -maxdepth 3 -name '*.app' -prune -exec "$lsregister" -u {} \;
    ;;
  forget)
    shift
    for app in "$@"; do
      "$lsregister" -u "$app" 2>/dev/null || true
    done
    ;;
  register)
    "$lsregister" -f "${2:?$usage}"
    ;;
  *)
    echo "$usage" >&2
    exit 2
    ;;
esac
