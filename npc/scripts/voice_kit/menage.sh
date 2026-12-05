#!/usr/bin/env bash
# Ménage après les tests d'écoute : libère l'espace pris par le kit. Montre d'abord ce qui prend de la place,
# demande avant de supprimer chaque catégorie, et ne touche à rien d'autre que ce que le kit a créé.
#
#   ./menage.sh [dossier]          (défaut : ./kit-voix) interactif
#   ./menage.sh --tout [dossier]   supprime tout, sans question, y compris vos écoutes (tour*/ : notes et clés)
#   ./menage.sh --oui [dossier]    sans question, mais GARDE vos écoutes (tour*/phrase-*, notes.txt, cle.txt, temps.txt)
#
# Ce que le kit crée :  dans le dossier : sherpa/ (programme de synthèse), models/ (voix), venv-qwen3*/ (Python + PyTorch),
#   .uv-boot/ (installeur), tour*/ (vos écoutes) ;  hors du dossier : le cache Hugging Face des modèles Qwen3-TTS
#   (~/.cache/huggingface/hub/models--Qwen--Qwen3-TTS*) et le cache de noyaux MIOpen (~/.cache/miopen, ~/.config/miopen).
# Jamais touchés : votre Python, vos autres modèles Hugging Face, `uv` et ses Python partagés.
set -euo pipefail

MODE=ask; ARGS=()
for a in "$@"; do
  case "$a" in --tout) MODE=all ;; --oui) MODE=yes ;; -h|--help) sed -n '2,13p' "$0"; exit 0 ;; *) ARGS+=("$a") ;; esac
done
DIR="${ARGS[0]:-./kit-voix}"
[[ -d "$DIR" ]] || { echo "Pas de dossier $DIR : rien à nettoyer."; exit 0; }
DIR="$(cd "$DIR" && pwd)"
# Garde-fou : on ne travaille que dans un dossier qui ressemble bien à celui du kit.
if ! compgen -G "$DIR/sherpa" >/dev/null && ! compgen -G "$DIR/models" >/dev/null && ! compgen -G "$DIR/tour*" >/dev/null && ! compgen -G "$DIR/venv-qwen3*" >/dev/null; then
  echo "$DIR ne ressemble pas à un dossier du kit (ni sherpa, models, tour*, venv-qwen3*) : je ne touche à rien." >&2
  exit 1
fi

HF="${HF_HOME:-$HOME/.cache/huggingface}/hub"
size() { du -sch "$@" 2>/dev/null | tail -n1 | cut -f1; }

# « nom | chemins… » : une catégorie par ligne, les chemins séparés par des espaces (sans espace dans leur nom).
shopt -s nullglob
declare -A CAT_PATHS CAT_NOTE
CATS=()
add() { CATS+=("$1"); CAT_NOTE[$1]="$2"; shift 2; CAT_PATHS[${CATS[-1]}]="$*"; }
add "python"   "environnements Python et PyTorch (le plus gros)"      "$DIR"/venv-qwen3* "$DIR/.uv-boot"
add "voix"     "voix téléchargées (Piper, Kokoro, Supertonic) et le programme sherpa-onnx" "$DIR/models" "$DIR/sherpa"
add "qwen"     "modèles Qwen3-TTS (cache Hugging Face, hors du dossier)" "$HF"/models--Qwen--Qwen3-TTS*
add "miopen"   "cache de noyaux de la carte AMD (se refait tout seul)" "$HOME/.cache/miopen" "$HOME/.config/miopen"
add "ecoutes"  "vos écoutes : phrases audio, notes, clés, temps"      "$DIR"/tour* "$DIR"/phrase-* "$DIR"/notes.txt "$DIR"/cle.txt "$DIR"/temps.txt

total=0
echo "Ce que le kit occupe :"
for c in "${CATS[@]}"; do
  existing=(); for p in ${CAT_PATHS[$c]}; do [[ -e "$p" ]] && existing+=("$p"); done
  CAT_PATHS[$c]="${existing[*]:-}"
  [[ ${#existing[@]} -eq 0 ]] && continue
  printf '  %-8s %6s   %s\n' "$c" "$(size "${existing[@]}")" "${CAT_NOTE[$c]}"
done
echo

removed=0
for c in "${CATS[@]}"; do
  [[ -z "${CAT_PATHS[$c]}" ]] && continue
  case "$MODE" in
    all) go=y ;;
    yes) [[ "$c" == ecoutes ]] && go=n || go=y ;;
    ask) read -r -p "Supprimer « $c » (${CAT_NOTE[$c]}) ? [o/N] " ans; [[ "$ans" =~ ^[oOyY]$ ]] && go=y || go=n ;;
  esac
  [[ "$go" == y ]] || { echo "  → « $c » gardé."; continue; }
  for p in ${CAT_PATHS[$c]}; do
    # Dernier garde-fou : jamais la racine, le dossier personnel, ni un chemin vide.
    [[ -n "$p" && "$p" != "/" && "$p" != "$HOME" && "$p" != "$DIR" ]] || { echo "  chemin refusé : $p" >&2; continue; }
    rm -rf -- "$p"
  done
  echo "  → « $c » supprimé."
  removed=1
done

# Un dossier du kit vidé disparaît aussi.
rmdir "$DIR" 2>/dev/null && echo "Dossier $DIR supprimé (il était vide)." || true
[[ $removed -eq 1 ]] || echo "Rien de supprimé."
echo "Gardé volontairement : votre Python, vos autres modèles Hugging Face, uv et ses Python partagés (~/.local/share/uv)."
