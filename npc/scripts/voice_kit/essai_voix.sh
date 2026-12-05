#!/usr/bin/env bash
# Test d'écoute à l'aveugle des voix de synthèse françaises (Linux x86_64, sans Python).
#
#   ./essai_voix.sh [dossier]        (défaut : ./kit-voix)
#
# Télécharge sherpa-onnx (programme de synthèse) et quelques voix, puis dit les MÊMES phrases
# (phrases.txt) avec chaque voix. Les voix sont rangées sous des lettres : A, B, C… Vous écoutez
# sans savoir laquelle est laquelle ; la correspondance est dans cle.txt, à ouvrir APRÈS.
#
#   phrase-01/A.wav  phrase-01/B.wav  …   (même phrase, voix différentes)
#
# Variables : SHERPA_TTS=/chemin/sherpa-onnx-offline-tts  pour utiliser un programme déjà installé ;
#             THREADS=4  nombre de fils de calcul.
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OUT="${1:-./kit-voix}"
THREADS="${THREADS:-4}"
# La dernière version 1.x : la 2.x a retiré espeak-ng, dont les voix françaises ont besoin.
VERSION="v1.13.8"
REL="https://github.com/k2-fsa/sherpa-onnx/releases/download"

mkdir -p "$OUT"
cd "$OUT"

fetch() { # url dossier-attendu
  local url="$1" dir="$2" file
  [[ -d "$dir" ]] && return 0
  file="$(basename "$url")"
  echo "Téléchargement : $file"
  curl -fL --progress-bar -o "$file" "$url"
  mkdir -p "$dir"
  tar xjf "$file" -C "$dir" --strip-components=1
  rm -f "$file"
}

if [[ -n "${SHERPA_TTS:-}" ]]; then
  TTS="$SHERPA_TTS"
else
  fetch "$REL/$VERSION/sherpa-onnx-$VERSION-linux-x64-shared.tar.bz2" sherpa
  TTS="$PWD/sherpa/bin/sherpa-onnx-offline-tts"
  export LD_LIBRARY_PATH="$PWD/sherpa/lib:${LD_LIBRARY_PATH:-}"
fi

M="$REL/tts-models"
for m in vits-piper-fr_FR-siwis-medium vits-piper-fr_FR-miro-high vits-piper-fr_FR-tom-medium \
         vits-piper-fr_FR-upmc-medium kokoro-int8-multi-lang-v1_0; do
  fetch "$M/$m.tar.bz2" "models/$m"
done

# Une voix : « étiquette | type | modèle | numéro de voix ».
VOICES=(
  "Piper siwis (femme)|piper|vits-piper-fr_FR-siwis-medium|0"
  "Piper miro haute qualité|piper|vits-piper-fr_FR-miro-high|0"
  "Piper tom (homme)|piper|vits-piper-fr_FR-tom-medium|0"
  "Piper upmc, voix 1|piper|vits-piper-fr_FR-upmc-medium|0"
  "Piper upmc, voix 2|piper|vits-piper-fr_FR-upmc-medium|1"
  "Kokoro ff_siwis (femme)|kokoro|kokoro-int8-multi-lang-v1_0|30"
)

# Mélange : l'ordre des lettres ne dit rien de la voix.
mapfile -t ORDER < <(printf '%s\n' "${!VOICES[@]}" | shuf)
LETTERS=(A B C D E F G H I J)

: > cle.txt
: > notes.txt
printf 'Note chaque voix de 1 à 5 (1 = robot, 5 = on croirait un humain), et dis si tu la\nreprendrais pour un PNJ.\n\n' > notes.txt

synth() { # type modèle sid texte sortie
  local kind="$1" model="$2" sid="$3" text="$4" wav="$5" d="models/$2" onnx
  if [[ "$kind" == piper ]]; then
    onnx="$(ls "$d"/*.onnx | head -n1)"
    "$TTS" --vits-model="$onnx" --vits-tokens="$d/tokens.txt" --vits-data-dir="$d/espeak-ng-data" \
      --num-threads="$THREADS" --sid="$sid" --output-filename="$wav" "$text"
  else
    "$TTS" --kokoro-model="$d/model.int8.onnx" --kokoro-voices="$d/voices.bin" --kokoro-tokens="$d/tokens.txt" \
      --kokoro-data-dir="$d/espeak-ng-data" --kokoro-lang=fr \
      --num-threads="$THREADS" --sid="$sid" --output-filename="$wav" "$text"
  fi
}

n=0
while IFS= read -r phrase || [[ -n "$phrase" ]]; do
  [[ -z "$phrase" ]] && continue
  n=$((n + 1))
  dir="$(printf 'phrase-%02d' "$n")"
  mkdir -p "$dir"
  printf '%s : %s\n' "$dir" "$phrase" >> notes.txt
  for i in "${!ORDER[@]}"; do
    IFS='|' read -r label kind model sid <<< "${VOICES[${ORDER[$i]}]}"
    letter="${LETTERS[$i]}"
    wav="$dir/$letter.wav"
    start=$(date +%s.%N)
    if synth "$kind" "$model" "$sid" "$phrase" "$wav" >/dev/null 2>"$dir/$letter.log"; then
      secs=$(awk -v a="$start" -v b="$(date +%s.%N)" 'BEGIN{printf "%.2f", b-a}')
      printf '%s %s : %s s de calcul\n' "$dir" "$letter" "$secs" >> temps.txt
      rm -f "$dir/$letter.log"
    else
      echo "ÉCHEC $dir $letter ($label) : voir $dir/$letter.log" >&2
    fi
  done
done < "$HERE/phrases.txt"

for i in "${!ORDER[@]}"; do
  IFS='|' read -r label _ <<< "${VOICES[${ORDER[$i]}]}"
  printf '%s = %s\n' "${LETTERS[$i]}" "$label" >> cle.txt
  printf '%s : \n' "${LETTERS[$i]}" >> notes.txt
done

echo
echo "Fini. Écoutez les dossiers phrase-01, phrase-02… (une phrase, plusieurs voix A à ${LETTERS[$((${#ORDER[@]} - 1))]})."
echo "Remplissez notes.txt, puis ouvrez cle.txt pour savoir qui est qui, et temps.txt pour le calcul."
