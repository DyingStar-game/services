#!/usr/bin/env bash
# Tour 4 : Supertonic 3 (modèle léger et très rapide, ONNX, sur processeur, sans Python ni carte graphique).
#
#   ./essai_supertonic.sh [dossier]      (défaut : ./kit-voix ; télécharge sherpa-onnx s'il n'y est pas : ~30 Mo)
#
# Dit les mêmes phrases (phrases2.txt) avec les voix du modèle, lettres mélangées, à l'aveugle :
#   <dossier>/tour4/phrase-NN/A.wav …    la correspondance est dans tour4/cle.txt (à ouvrir APRÈS), avec le temps de calcul.
#
#   STEPS=8   qualité (5 = plus vite, 12 = plus fin) ;   THREADS=4
#   VOIX=0,3,7   n'essayer que ces numéros de voix (par défaut toutes, jusqu'à 16 : beaucoup à écouter)
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OUT="${1:-./kit-voix}"
THREADS="${THREADS:-4}"
STEPS="${STEPS:-8}"
MODEL="sherpa-onnx-supertonic-3-tts-int8-2026-05-11"
mkdir -p "$OUT"
cd "$OUT"
# La dernière version 1.x de sherpa-onnx (la 2.x a retiré espeak-ng ; Supertonic, lui, marche aussi en 1.13).
VERSION="v1.13.8"
if [[ -z "${SHERPA_TTS:-}" && ! -x sherpa/bin/sherpa-onnx-offline-tts ]]; then
  echo "Téléchargement : sherpa-onnx $VERSION (environ 30 Mo)"
  curl -fL --progress-bar -o sherpa.tar.bz2 \
    "https://github.com/k2-fsa/sherpa-onnx/releases/download/$VERSION/sherpa-onnx-$VERSION-linux-x64-shared.tar.bz2"
  rm -rf sherpa; mkdir -p sherpa
  tar xjf sherpa.tar.bz2 -C sherpa --strip-components=1
  rm -f sherpa.tar.bz2
fi
TTS="${SHERPA_TTS:-$PWD/sherpa/bin/sherpa-onnx-offline-tts}"
[[ -n "${SHERPA_TTS:-}" ]] || export LD_LIBRARY_PATH="$PWD/sherpa/lib:${LD_LIBRARY_PATH:-}"

if [[ ! -d "models/$MODEL" ]]; then
  mkdir -p models
  echo "Téléchargement : $MODEL (environ 130 Mo)"
  curl -fL --progress-bar -o "models/$MODEL.tar.bz2" \
    "https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/$MODEL.tar.bz2"
  mkdir -p "models/$MODEL"
  tar xjf "models/$MODEL.tar.bz2" -C "models/$MODEL" --strip-components=1
  rm -f "models/$MODEL.tar.bz2"
fi
d="models/$MODEL"

synth() { # numéro de voix, texte, sortie
  "$TTS" --supertonic-duration-predictor="$d/duration_predictor.int8.onnx" \
    --supertonic-text-encoder="$d/text_encoder.int8.onnx" --supertonic-tts-json="$d/tts.json" \
    --supertonic-unicode-indexer="$d/unicode_indexer.bin" --supertonic-vector-estimator="$d/vector_estimator.int8.onnx" \
    --supertonic-vocoder="$d/vocoder.int8.onnx" --supertonic-voice-style="$d/voice.bin" \
    --lang=fr --num-steps="$STEPS" --num-threads="$THREADS" --sid="$1" --output-filename="$3" "$2"
}

mkdir -p tour4
first="$(grep -m1 . "$HERE/phrases2.txt")"
# Les voix existantes : on essaie les numéros jusqu'au premier refus.
VALID=()
if [[ -n "${VOIX:-}" ]]; then
  IFS=, read -r -a VALID <<< "$VOIX"
else
  for sid in $(seq 0 15); do
    synth "$sid" "$first" tour4/_sonde.wav >/dev/null 2>&1 && VALID+=("$sid") || break
  done
fi
rm -f tour4/_sonde.wav
((${#VALID[@]})) || { echo "Aucune voix n'a pu être générée : relancez avec les messages d'erreur visibles." >&2; exit 1; }
echo "${#VALID[@]} voix trouvées."

mapfile -t ORDER < <(printf '%s\n' "${VALID[@]}" | shuf)
LETTERS=(A B C D E F G H I J K L M N O P)
: > tour4/cle.txt; : > tour4/temps.txt
printf 'Note chaque voix de 1 (robot) à 5 (humain) et dis ce que tu entends encore.\n\n' > tour4/notes.txt

duration() { python3 - "$1" <<'P'
import sys, wave
w = wave.open(sys.argv[1]); print(f"{w.getnframes() / w.getframerate():.2f}")
P
}

n=0
while IFS= read -r phrase || [[ -n "$phrase" ]]; do
  [[ -z "$phrase" ]] && continue
  n=$((n + 1))
  dir="$(printf 'tour4/phrase-%02d' "$n")"
  mkdir -p "$dir"
  echo "Phrase $n : ${phrase:0:50}…  (${#ORDER[@]} voix)"
  printf '%s : %s\n' "$dir" "$phrase" >> tour4/notes.txt
  for i in "${!ORDER[@]}"; do
    letter="${LETTERS[$i]}"
    start=$(date +%s.%N)
    if synth "${ORDER[$i]}" "$phrase" "$dir/$letter.wav" >/dev/null 2>"$dir/$letter.log"; then
      secs=$(awk -v a="$start" -v b="$(date +%s.%N)" 'BEGIN{printf "%.2f", b-a}')
      printf '%s %s : %s s de calcul pour %s s de voix\n' "$dir" "$letter" "$secs" "$(duration "$dir/$letter.wav")" >> tour4/temps.txt
      rm -f "$dir/$letter.log"
    else
      echo "ÉCHEC $dir $letter : voir $dir/$letter.log" >&2
    fi
  done
done < "$HERE/phrases2.txt"

for i in "${!ORDER[@]}"; do
  printf '%s = voix numéro %s de Supertonic 3\n' "${LETTERS[$i]}" "${ORDER[$i]}" >> tour4/cle.txt
  printf '%s : \n' "${LETTERS[$i]}" >> tour4/notes.txt
done
echo "Fini : écoutez tour4/phrase-01 … ; notes dans tour4/notes.txt ; la clé (APRÈS) dans tour4/cle.txt ; les temps dans tour4/temps.txt."
