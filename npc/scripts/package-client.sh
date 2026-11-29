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
out="dist/$name"
rm -rf "$out"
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
cp docs/INSTALL_CLIENT.md "$out/LISEZMOI.md"
cp client-openapi.yaml "$out/"
cp scripts/npc-client-local.sh "$out/"

cd dist
if [[ "$target" == *windows* ]]; then
    rm -f "$name.zip"
    if command -v zip >/dev/null; then zip -qr "$name.zip" "$name"; else 7z a -bd "$name.zip" "$name" >/dev/null; fi
    echo "dist/$name.zip"
else
    tar -czf "$name.tar.gz" "$name"
    echo "dist/$name.tar.gz"
fi
