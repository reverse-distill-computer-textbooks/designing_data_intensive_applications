#!/bin/sh
set -eu
cd "$(dirname "$0")"
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
for lab in python/*.py; do
    printf '\nPython %s\n' "$lab"
    python3 "$lab"
done
for lab in rust/*.rs; do
    printf '\nRust %s\n' "$lab"
    rustc --edition=2021 -D warnings "$lab" -o "$out/lab"
    "$out/lab"
done
