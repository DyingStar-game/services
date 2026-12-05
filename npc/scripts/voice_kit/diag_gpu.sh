#!/usr/bin/env bash
# Pourquoi PyTorch ne voit pas la carte AMD ? Affiche ce qu'il faut pour le savoir. Ne modifie rien.
#   ./diag_gpu.sh [dossier]      (défaut : ./kit-voix ; utilise venv-qwen3-rocm s'il existe)
OUT="${1:-./kit-voix}"
PY="$OUT/venv-qwen3-rocm/bin/python"
echo "== Le noyau et la carte"
uname -r
lspci -nn 2>/dev/null | grep -iE "vga|display|3d" || echo "(lspci absent)"
echo; echo "== L'accès au calcul (le point le plus fréquent)"
ls -l /dev/kfd /dev/dri/renderD* 2>&1
echo "Vos groupes : $(id -nG)"
getent group render video | sed 's/^/groupe : /'
echo "(il faut être dans les groupes « render » et « video »)"
echo; echo "== Le pilote"
lsmod 2>/dev/null | grep -E "^amdgpu|^amdkfd" | head -3 || true
command -v rocminfo >/dev/null && rocminfo 2>&1 | grep -E "Name:|gfx" | head -6 || echo "(rocminfo absent : ce n'est pas obligatoire pour PyTorch)"
echo; echo "== PyTorch"
if [[ -x "$PY" ]]; then
  HSA_OVERRIDE_GFX_VERSION="${HSA_OVERRIDE_GFX_VERSION:-10.3.0}" "$PY" - <<'P'
import os, torch
print("torch", torch.__version__, "| hip", torch.version.hip, "| cuda", torch.version.cuda)
print("HSA_OVERRIDE_GFX_VERSION =", os.environ.get("HSA_OVERRIDE_GFX_VERSION"))
print("cartes visibles :", torch.cuda.device_count(), "| disponible :", torch.cuda.is_available())
try:
    torch.zeros(1).cuda()
    print("test d'allocation : ok")
except Exception as e:
    print("test d'allocation : ÉCHEC ->", e)
P
else
  echo "(pas d'environnement $PY : lancez d'abord BACKEND=rocm ./essai_qwen3.sh)"
fi
