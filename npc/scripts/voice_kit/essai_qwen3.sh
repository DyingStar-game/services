#!/usr/bin/env bash
# Tour 3 : Qwen3-TTS (Python), à l'aveugle, à côté des voix Piper du tour 1.
#
#   ./essai_qwen3.sh [dossier]        (défaut : ./kit-voix ; résultats dans <dossier>/tour3)
#
#   QUICK=1  ne teste que les modèles 0.6B (moins de mémoire, bien plus rapide)
#   BACKEND=rocm  carte AMD (PyTorch ROCm ; ROCM=6.4 par défaut). Il faut être dans les groupes render et video. BACKEND=cuda : carte NVIDIA. Sans BACKEND : le processeur (lent, mais sûr).
#
# Installe tout dans <dossier>/venv-qwen3 (supprimable) et télécharge les modèles dans le cache de
# Hugging Face (~1,2 Go le 0.6B, ~3,5 Go chaque 1.7B). Aucun accès à vos fichiers en dehors du dossier.
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OUT="${1:-./kit-voix}"
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"

# SoX (outil système) : qwen-tts s'en sert pour l'audio ; sans lui, un avertissement puis des échecs.
if ! command -v sox >/dev/null; then
  echo "Il manque SoX. Installez-le (Ubuntu/Kubuntu) :  sudo apt install sox libsox-fmt-all" >&2
  echo "puis relancez ce script." >&2
  exit 1
fi

BACKEND="${BACKEND:-cpu}"
case "$BACKEND" in
  cpu) export DEVICE="${DEVICE:-cpu}"; INDEX="https://download.pytorch.org/whl/cpu" ;;
  # DEVICE=cuda : le script choisit la carte qui a le plus de mémoire (pas le processeur graphique intégré).
  # Cartes RX 6000 (RDNA2), non listées par ROCm : lancer avec HSA_OVERRIDE_GFX_VERSION=10.3.0. Les RX 7000 n'en ont pas besoin.
  rocm) export DEVICE="${DEVICE:-cuda}"; INDEX="https://download.pytorch.org/whl/rocm${ROCM:-6.4}"
        # Vitesse : noyaux d'attention rapides (encore « expérimentaux » côté PyTorch) et recherche de noyaux MIOpen
        # limitée au premier passage. Des réglages à retirer (VAR= ./essai_qwen3.sh) si quelque chose se comporte mal.
        export TORCH_ROCM_AOTRITON_ENABLE_EXPERIMENTAL="${TORCH_ROCM_AOTRITON_ENABLE_EXPERIMENTAL:-1}"
        export MIOPEN_FIND_MODE="${MIOPEN_FIND_MODE:-FAST}" ;;
  cuda) export DEVICE="${DEVICE:-cuda}"; INDEX="" ;;
  *) echo "BACKEND : cpu, rocm ou cuda" >&2; exit 1 ;;
esac
# L'environnement processeur garde son nom d'origine (déjà installé chez vous).
SUFFIX=""; [[ "$BACKEND" == cpu ]] || SUFFIX="-$BACKEND"
VENV="$OUT/venv-qwen3$SUFFIX"
export TOUR="tour3$SUFFIX"   # chaque variante a son dossier de résultats : rien n'est écrasé

# Un environnement n'est bon que s'il est allé jusqu'au bout de l'installation (marqueur .pret) :
# un dossier laissé à moitié par une installation interrompue est refait.
# Le marqueur porte la version de la recette d'installation : une recette corrigée refait l'environnement.
RECETTE=2
if [[ "$(cat "$VENV/.pret" 2>/dev/null)" != "$RECETTE" ]]; then
  rm -rf "$VENV"
  # Qwen3-TTS veut Python 3.12 (le Python 3.14 du système n'a pas tous les paquets). `uv` le fournit :
  # on l'utilise s'il existe, sinon on l'installe dans un dossier temporaire à part.
  UV="$(command -v uv || true)"
  if [[ -z "$UV" ]]; then
    python3 -m venv "$OUT/.uv-boot"
    "$OUT/.uv-boot/bin/pip" install -q uv
    UV="$OUT/.uv-boot/bin/uv"
  fi
  "$UV" venv --python 3.12 "$VENV"
  PIP=("$UV" pip install --python "$VENV/bin/python")
  # D'abord qwen-tts (qui tire un PyTorch de PyPI, variante NVIDIA), PUIS torch et torchaudio ensemble depuis le
  # bon index, en remplacement : dans l'autre ordre, qwen-tts écrase le PyTorch choisi (erreur libcudart, ou « Found
  # no NVIDIA driver » sur une carte AMD).
  "${PIP[@]}" -U qwen-tts soundfile
  if [[ -n "$INDEX" ]]; then
    "${PIP[@]}" --reinstall torch torchaudio --index-url "$INDEX"
  fi
  "$VENV/bin/python" -c "import soundfile, torch, torchaudio, qwen_tts" # échoue ici, clairement, si quelque chose manque
  if [[ "$BACKEND" == rocm ]]; then
    "$VENV/bin/python" -c "import sys, torch; sys.exit(0 if torch.version.hip else 'Ce PyTorch n est pas une version ROCm (hip=None).')"
  fi
  echo "$RECETTE" > "$VENV/.pret"
fi

"$VENV/bin/python" "$HERE/essai_qwen3.py" "$OUT"
