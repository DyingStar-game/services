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

if [[ ! -x "$VENV/bin/python" ]]; then
  if command -v uv >/dev/null; then
    uv venv --python 3.12 "$VENV"
    PIP=(uv pip install --python "$VENV/bin/python")
  else
    python3 -m venv "$VENV"
    PIP=("$VENV/bin/pip" install)
  fi
  # PyTorch pour processeur : bien plus léger que celui qui embarque CUDA.
  if [[ "${DEVICE:-cpu}" == cpu ]]; then
    "${PIP[@]}" torch --index-url https://download.pytorch.org/whl/cpu
  fi
  "${PIP[@]}" -U qwen-tts soundfile
fi

"$VENV/bin/python" "$HERE/essai_qwen3.py" "$OUT"
