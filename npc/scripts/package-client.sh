#!/usr/bin/env bash
# Package npc-client for players: its binary, the files it reads (config/),
# and how to start it (LISEZMOI.md). Run from npc/ after building the studio
# (`make studio`) and the binary (`cargo build --release --bin npc-client`).
#
#   scripts/package-client.sh <version> <target> [<binary>]
#
# Writes dist/npc-client-<version>-<target>.tar.gz (.zip for Windows).
set -euo pipefail

version="${1:?version, e.g. 0.3.0}"
target="${2:?target, e.g. x86_64-unknown-linux-gnu}"
exe=npc-client
[[ "$target" == *windows* ]] && exe=npc-client.exe
binary="${3:-target/$target/release/$exe}"
[[ -f "$binary" ]] || binary="target/release/$exe"
[[ -f "$binary" ]] || { echo "no $exe built ($binary)" >&2; exit 1; }
[[ -f studio/dist/index.html ]] || echo "warning: studio/dist is missing: the binary was built without its studio" >&2

name="npc-client-$version-$target"
# Built apart, then packed: the folder of that name in dist/ may be a client in
# use (its memory, its npc-client.env), which is never wiped.
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
out="$stage/$name"
mkdir -p "$out"
cp "$binary" "$out/$exe"
# The files it reads, without the service's old NPC rosters.
mkdir -p "$out/config"
for f in config/*; do
    case "$(basename "$f")" in
        npcs*.yaml | npcs*.yaml.sample) ;;
        *) cp -R "$f" "$out/config/" ;;
    esac
done
# Never a memory kept here by a local run: each player's client starts with its own.
find "$out/config" -type d -name memory -prune -exec rm -rf {} +
cp docs/INSTALL_CLIENT.md "$out/LISEZMOI.md"
cp client-openapi.yaml "$out/"

mkdir -p dist
if [[ "$target" == *windows* ]]; then
    rm -f "dist/$name.zip"
    (cd "$stage" && if command -v zip >/dev/null; then zip -qr "$OLDPWD/dist/$name.zip" "$name"; else 7z a -bd "$OLDPWD/dist/$name.zip" "$name" >/dev/null; fi)
    echo "dist/$name.zip"
else
    tar -czf "dist/$name.tar.gz" -C "$stage" "$name"
    echo "dist/$name.tar.gz"
fi
# The unpacked folder beside it is updated in place: the program and the shipped
# files, never what a client there keeps (its memory, its settings). Stop that
# client first: its program is replaced.
mkdir -p "dist/$name"
# Unlinked first: a running program cannot be written over ("text file busy").
rm -f "dist/$name/$exe"
# The shipped files are replaced as a whole (one no longer shipped goes), the
# client's own kept: its memory (`config/**/memory`) and `npc-client.env`.
if [[ -d "dist/$name/config" ]]; then
    find "dist/$name/config" -mindepth 1 \( -type d -name memory -prune \) -o \( -type f -print \) | xargs -r rm -f
    find "dist/$name/config" -mindepth 1 -type d -empty -delete
fi
cp -R "$out/." "dist/$name/"
