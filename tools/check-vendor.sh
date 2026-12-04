#!/bin/bash
# The crates in vendor/ are crates.io's plus tools/vendor/<name>.patch,
# and nothing else. Run after changing one with --write to redo the patch.
set -euo pipefail
cd "$(dirname "$0")/.."
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
skip=(-x .cargo-ok -x .cargo_vcs_info.json -x Cargo.lock)
status=0
while read -r name version sum; do
    curl -sSfL "https://static.crates.io/crates/$name/$name-$version.crate" -o "$work/$name.crate"
    echo "$sum  $work/$name.crate" | sha256sum -c --quiet
    mkdir "$work/$name"
    tar -xzf "$work/$name.crate" -C "$work/$name" --strip-components=1
    if [ "${1:-}" = --write ]; then
        mkdir "$work/$name.d"
        cp -r "$work/$name" "$work/$name.d/a"
        cp -r "vendor/$name" "$work/$name.d/b"
        (cd "$work/$name.d" && { diff -ruN "${skip[@]}" a b || [ $? = 1 ]; }) |
            sed -E 's/^((---|\+\+\+) [^\t]+)\t.*/\1/' > "tools/vendor/$name.patch"
    fi
    patch -s -d "$work/$name" -p1 < "tools/vendor/$name.patch"
    if diff -r "${skip[@]}" "$work/$name" "vendor/$name"; then
        echo "$name $version: as published, plus its patch"
    else
        echo "$name $version: vendor/ differs from the published crate and its patch" >&2
        status=1
    fi
done <<'LIST'
quinn-proto 0.11.19 0e750cca55fe4f0439a15d0bb529da9651e79993e8e72c61a899a36d462befbe
i-slint-core 1.18.1 ed2ea15059d70bc31b1a8b1eb4c34f2c5df04cb7e53f36179b43c0261231d646
i-slint-backend-android-activity 1.18.1 70d538003a566d7312572ac1435be0704934e46a63d55abdabede513f72332cb
LIST
exit "$status"
