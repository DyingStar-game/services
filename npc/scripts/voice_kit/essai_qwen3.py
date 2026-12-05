#!/usr/bin/env python3
"""Tour 3 : Qwen3-TTS (voix prédéfinies et voix « dessinées ») contre vos deux meilleures voix Piper.

Lancé par essai_qwen3.sh. Même principe que les tours 1 et 2 : les mêmes phrases, des lettres mélangées,
la clé dans cle.txt à ouvrir APRÈS l'écoute. Les voix Piper du tour 1 (upmc 1 et 2) sont rangées parmi les
lettres comme références, pour les 6 premières phrases.
"""
import os
import random
import re
import shutil
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
TOUR1 = Path(sys.argv[1] if len(sys.argv) > 1 else "kit-voix").resolve()
OUT = TOUR1 / os.environ.get("TOUR", "tour3")
DEVICE = os.environ.get("DEVICE", "cpu")  # cpu, ou cuda:0 (carte NVIDIA, ou AMD avec PyTorch ROCm)
QUICK = os.environ.get("QUICK") == "1"  # seulement les modèles 0.6B (moins de mémoire, plus rapide)

PHRASES = [p for p in (HERE / "phrases2.txt").read_text(encoding="utf-8").splitlines() if p.strip()]

# (étiquette, modèle, appel, paramètres)
FR = "French"
GRUFF = ("A gruff middle-aged French man with a low, slightly rough voice, speaking slowly like a tired "
         "warehouse worker. Natural, spoken, conversational French, no announcer tone.")
WARM = ("A warm, friendly young French woman with a natural conversational delivery, a little breathy, "
        "relaxed rhythm, expressive intonation on questions. Spoken French, not a presenter.")
VARIANTS = [
    ("Qwen 0.6B voix Aiden", "Qwen/Qwen3-TTS-12Hz-0.6B-CustomVoice", "custom", {"speaker": "Aiden"}),
    ("Qwen 0.6B voix Serena", "Qwen/Qwen3-TTS-12Hz-0.6B-CustomVoice", "custom", {"speaker": "Serena"}),
    ("Qwen 1.7B voix Ryan", "Qwen/Qwen3-TTS-12Hz-1.7B-CustomVoice", "custom", {"speaker": "Ryan"}),
    ("Qwen 1.7B voix Serena", "Qwen/Qwen3-TTS-12Hz-1.7B-CustomVoice", "custom", {"speaker": "Serena"}),
    ("Qwen 1.7B voix dessinée : homme bourru", "Qwen/Qwen3-TTS-12Hz-1.7B-VoiceDesign", "design", {"instruct": GRUFF}),
    ("Qwen 1.7B voix dessinée : femme chaleureuse", "Qwen/Qwen3-TTS-12Hz-1.7B-VoiceDesign", "design", {"instruct": WARM}),
]
if QUICK:
    VARIANTS = [v for v in VARIANTS if "0.6B" in v[1]]


def piper_references():
    """Les voix Piper upmc du tour 1 : (étiquette, {n° de phrase: fichier})."""
    key = TOUR1 / "cle.txt"
    if not key.exists():
        return []
    out = []
    for line in key.read_text(encoding="utf-8").splitlines():
        m = re.match(r"([A-Z]) = (Piper upmc.*)", line)
        if not m:
            continue
        files = {n: TOUR1 / f"phrase-{n:02d}" / f"{m.group(1)}.wav" for n in range(1, 7)}
        out.append((f"(référence) {m.group(2)}", {n: f for n, f in files.items() if f.exists()}))
    return out


def main():
    import soundfile as sf
    import torch
    from qwen_tts import Qwen3TTSModel

    dtype = getattr(torch, os.environ.get("DTYPE") or ("float32" if DEVICE == "cpu" else "bfloat16"))
    device = DEVICE
    if device != "cpu":
        if not torch.cuda.is_available():
            sys.exit(f"DEVICE={device} mais PyTorch ne voit aucune carte : lancez ./diag_gpu.sh "
                     f"(torch {torch.__version__}, hip {torch.version.hip}).")
        for i in range(torch.cuda.device_count()):
            pr = torch.cuda.get_device_properties(i)
            print(f"  cuda:{i} {pr.name} · {getattr(pr, 'gcnArchName', '?')} · {pr.total_memory // 2**20} Mo", flush=True)
        if device == "cuda":  # la carte la mieux dotée en mémoire, pas le processeur graphique intégré
            best = max(range(torch.cuda.device_count()), key=lambda i: torch.cuda.get_device_properties(i).total_memory)
            device = f"cuda:{best}"
    where = torch.cuda.get_device_name(int(device.split(":")[1])) if device != "cpu" else "processeur"
    arch = getattr(torch.cuda.get_device_properties(int(device.split(":")[1])), "gcnArchName", "?") if device != "cpu" else ""
    print(f"Calcul sur : {where} {arch} ({device}, {dtype})  [gfx1100 = RX 7900 ; gfx1036 = processeur graphique intégré]", flush=True)
    tmp = OUT / "_tmp"
    shutil.rmtree(OUT, ignore_errors=True)
    tmp.mkdir(parents=True)

    made = []  # (étiquette, {n° de phrase: fichier}, secondes de calcul, secondes d'audio)
    by_model = {}
    for v in VARIANTS:
        by_model.setdefault(v[1], []).append(v)
    for model_id, variants in by_model.items():
        print(f"\n== {model_id} ({DEVICE}) : chargement…", flush=True)
        model = Qwen3TTSModel.from_pretrained(model_id, device_map=device, dtype=dtype)
        for label, _, kind, params in variants:
            files, spent, audio = {}, 0.0, 0.0
            for n, text in enumerate(PHRASES, 1):
                t0 = time.time()
                if kind == "custom":
                    wavs, sr = model.generate_custom_voice(text=text, language=FR, speaker=params["speaker"])
                else:
                    wavs, sr = model.generate_voice_design(text=text, language=FR, instruct=params["instruct"])
                took = time.time() - t0
                spent += took
                audio += len(wavs[0]) / sr
                f = tmp / f"{len(made)}-{n:02d}.wav"
                sf.write(str(f), wavs[0], sr)
                files[n] = f
                print(f"  {label} · phrase {n}/{len(PHRASES)} : {took:.1f} s pour {len(wavs[0]) / sr:.1f} s de voix", flush=True)
            made.append((label, files, spent, audio))
        del model

    for label, files in piper_references():
        made.append((label, files, 0.0, 0.0))

    order = list(range(len(made)))
    random.shuffle(order)
    letters = "ABCDEFGHIJKLMNOP"
    key, notes = [], ["Note chaque version de 1 (robot) à 5 (humain) et dis ce que tu entends encore.\n"]
    for n, text in enumerate(PHRASES, 1):
        d = OUT / f"phrase-{n:02d}"
        d.mkdir()
        notes.append(f"phrase-{n:02d} : {text}")
        for i, idx in enumerate(order):
            f = made[idx][1].get(n)
            if f:
                shutil.copy(f, d / f"{letters[i]}.wav")
    for i, idx in enumerate(order):
        label, _, spent, audio = made[idx]
        speed = f" — calcul {spent:.0f} s pour {audio:.0f} s de voix (x{spent / audio:.2f})" if audio else ""
        key.append(f"{letters[i]} = {label}{speed}")
        notes.append(f"{letters[i]} : ")
    (OUT / "cle.txt").write_text("\n".join(key) + "\n", encoding="utf-8")
    (OUT / "notes.txt").write_text("\n".join(notes) + "\n", encoding="utf-8")
    shutil.rmtree(tmp)
    print(f"\nFini : écoutez {OUT}/phrase-01 … ; notez dans notes.txt ; la clé est dans cle.txt (APRÈS).")


if __name__ == "__main__":
    main()
