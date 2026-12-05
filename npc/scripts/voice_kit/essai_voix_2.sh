#!/usr/bin/env bash
# Tour 2 : les deux voix retenues (Piper upmc 1 et 2) avec des réglages différents, à l'aveugle.
#
#   ./essai_voix_2.sh [dossier]      (défaut : ./kit-voix, celui du tour 1 : les voix y sont déjà)
#
# Réglages de Piper testés (ce sont ceux du modèle VITS) :
#   bruit      (--vits-noise-scale)   : variété du timbre et de l'intonation. Bas = plus régulier, plus plat.
#   bruit_w    (--vits-noise-scale-w) : variété du RYTHME. Haut = mots parfois écourtés ou « coupés ».
#   longueur   (--vits-length-scale)  : débit. 1,1 = un peu plus lent, souvent plus naturel.
#   texte      : « propre » remplace « … » (mal lu) par « ... » et ajoute un point final manquant.
#
# Résultat : tour2/phrase-NN/A.wav … ; la correspondance est dans tour2/cle.txt (à ouvrir APRÈS).
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OUT="${1:-./kit-voix}"
THREADS="${THREADS:-4}"
cd "$OUT"
[[ -d sherpa && -d models ]] || { echo "Lancez d'abord essai_voix.sh dans ce dossier." >&2; exit 1; }
TTS="${SHERPA_TTS:-$PWD/sherpa/bin/sherpa-onnx-offline-tts}"
[[ -n "${SHERPA_TTS:-}" ]] || export LD_LIBRARY_PATH="$PWD/sherpa/lib:${LD_LIBRARY_PATH:-}"

# « étiquette | numéro de voix | bruit | bruit_w | longueur | texte »
VOICES=(
  "voix 1 : de base|0|0.667|0.8|1.0|brut"
  "voix 1 : texte propre|0|0.667|0.8|1.0|propre"
  "voix 1 : rythme stable|0|0.667|0.45|1.0|propre"
  "voix 1 : stable et plus lente|0|0.55|0.45|1.1|propre"
  "voix 2 : de base|1|0.667|0.8|1.0|brut"
  "voix 2 : texte propre|1|0.667|0.8|1.0|propre"
  "voix 2 : rythme stable|1|0.667|0.45|1.0|propre"
  "voix 2 : stable et plus lente|1|0.55|0.45|1.1|propre"
)

clean() { # « … » mal lu ; point final si la phrase n'en a pas
  local t="${1//…/...}"
  [[ "$t" =~ [.\!\?]$ ]] || t="$t."
  printf '%s' "$t"
}

mapfile -t ORDER < <(printf '%s\n' "${!VOICES[@]}" | shuf)
LETTERS=(A B C D E F G H I J)
mkdir -p tour2
: > tour2/cle.txt
: > tour2/temps.txt
printf 'Note chaque version de 1 (robot) à 5 (humain), et dis ce que tu entends encore :\nmot coupé, intonation plate, question qui ne monte pas, rythme régulier…\n\n' > tour2/notes.txt

d="models/vits-piper-fr_FR-upmc-medium"
onnx="$(ls "$d"/*.onnx | head -n1)"

n=0
while IFS= read -r phrase || [[ -n "$phrase" ]]; do
  [[ -z "$phrase" ]] && continue
  n=$((n + 1))
  dir="$(printf 'tour2/phrase-%02d' "$n")"
  mkdir -p "$dir"
  printf '%s : %s\n' "$dir" "$phrase" >> tour2/notes.txt
  for i in "${!ORDER[@]}"; do
    IFS='|' read -r label sid ns nsw ls mode <<< "${VOICES[${ORDER[$i]}]}"
    letter="${LETTERS[$i]}"
    text="$phrase"; [[ "$mode" == propre ]] && text="$(clean "$phrase")"
    start=$(date +%s.%N)
    if "$TTS" --vits-model="$onnx" --vits-tokens="$d/tokens.txt" --vits-data-dir="$d/espeak-ng-data" \
        --vits-noise-scale="$ns" --vits-noise-scale-w="$nsw" --vits-length-scale="$ls" \
        --num-threads="$THREADS" --sid="$sid" --output-filename="$dir/$letter.wav" "$text" \
        >/dev/null 2>"$dir/$letter.log"; then
      printf '%s %s : %s s\n' "$dir" "$letter" "$(awk -v a="$start" -v b="$(date +%s.%N)" 'BEGIN{printf "%.2f", b-a}')" >> tour2/temps.txt
      rm -f "$dir/$letter.log"
    else
      echo "ÉCHEC $dir $letter : voir $dir/$letter.log" >&2
    fi
  done
done < "$HERE/phrases2.txt"

for i in "${!ORDER[@]}"; do
  IFS='|' read -r label _ <<< "${VOICES[${ORDER[$i]}]}"
  printf '%s = %s\n' "${LETTERS[$i]}" "$label" >> tour2/cle.txt
  printf '%s : \n' "${LETTERS[$i]}" >> tour2/notes.txt
done
echo "Fini : écoutez tour2/phrase-01 … (même phrase, versions A à ${LETTERS[$((${#ORDER[@]} - 1))]}). Remplissez tour2/notes.txt, puis ouvrez tour2/cle.txt."
