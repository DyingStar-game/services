#!/usr/bin/env bash
# Tour 3 : Qwen3-TTS (Python), à l'aveugle, à côté des voix Piper du tour 1.
#
#   ./essai_qwen3.sh [dossier]        (défaut : ./kit-voix ; résultats dans <dossier>/tour3)
#
#   QUICK=1  ne teste que les modèles 0.6B (moins de mémoire, bien plus rapide)
#   DEVICE=cuda:0  pour la carte graphique (PyTorch ROCm sur AMD ; sinon processeur, plus lent mais sans souci)
#
# Installe tout dans <dossier>/venv-qwen3 (supprimable) et télécharge les modèles dans le cache de
# Hugging Face (~1,2 Go le 0.6B, ~3,5 Go chaque 1.7B). Aucun accès à vos fichiers en dehors du dossier.
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OUT="${1:-./kit-voix}"
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
VENV="$OUT/venv-qwen3"

# SoX (outil système) : qwen-tts s'en sert pour l'audio ; sans lui, un avertissement puis des échecs.
if ! command -v sox >/dev/null; then
  echo "Il manque SoX. Installez-le (Ubuntu/Kubuntu) :  sudo apt install sox libsox-fmt-all" >&2
  echo "puis relancez ce script." >&2
  exit 1
fi

# Un environnement n'est bon que s'il est allé jusqu'au bout de l'installation (marqueur .pret) :
# un dossier laissé à moitié par une installation interrompue est refait.
if [[ ! -f "$VENV/.pret" ]]; then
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
  # Sur processeur : torch ET torchaudio ensemble, depuis l'index CPU. Sinon qwen-tts tire un torchaudio
  # CUDA, qui ne va pas avec ce torch (erreur libcudart).
  if [[ "${DEVICE:-cpu}" == cpu ]]; then
    "${PIP[@]}" torch torchaudio --index-url https://download.pytorch.org/whl/cpu
  fi
  "${PIP[@]}" -U qwen-tts soundfile
  "$VENV/bin/python" -c "import soundfile, torch, torchaudio, qwen_tts" # échoue ici, clairement, si quelque chose manque
  touch "$VENV/.pret"
fi

"$VENV/bin/python" "$HERE/essai_qwen3.py" "$OUT"
