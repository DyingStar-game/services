# Kit d'écoute : quelle voix de synthèse pour les PNJ ?

Le but : choisir **à l'oreille** une voix qui ne sonne ni robot ni IA (voir `docs/NPC_COMMUNICATION.md`
§4.3 bis). Rien n'est installé : tout est téléchargé dans un dossier, supprimable.

## Lancer

```bash
cd services/npc/scripts/voice_kit
./essai_voix.sh            # crée ./kit-voix (environ 400 Mo de téléchargement)
```

Linux x86_64 seulement (programme de synthèse `sherpa-onnx`, version 1.13.8). Sans carte graphique,
sans Python.

## Écouter

1. Ouvrez `kit-voix/phrase-01/` : la **même phrase** dite par plusieurs voix (`A.wav`, `B.wav`…).
   Les lettres sont mélangées : vous ne savez pas quelle voix est derrière chacune.
2. Notez dans `notes.txt` chaque lettre de 1 (robot) à 5 (humain), et si vous la prendriez pour un PNJ.
3. Seulement après : `cle.txt` dit quelle voix est quelle lettre, `temps.txt` le temps de calcul.

## À savoir

- **Non testé de bout en bout** : écrit sans pouvoir lancer le programme de synthèse (le conteneur de
  développement n'est pas compatible). Si une voix échoue, le script continue et laisse un `.log`
  (`phrase-NN/X.log`) : envoyez-le.
- Les voix **Piper** sont légères (CPU, très rapides). **Kokoro** est plus récent et souvent plus
  naturel, mais n'a qu'**une** voix française (féminine).
- Ce test dit lesquelles *sonnent* le mieux, pas encore lesquelles tiennent dans votre budget de
  ressources : une fois une voix choisie, on mesure sa charge pendant que le jeu tourne.
- Les voix les plus expressives (clonage de voix, XTTS, Chatterbox…) ne sont **pas** dans ce kit : elles
  demandent un autre programme et la carte graphique. Si aucune voix ici ne vous convainc, c'est la
  suite logique.

## Tour 2 : régler les deux meilleures voix

Après le tour 1, `essai_voix_2.sh` reprend les voix retenues (Piper *upmc*, voix 1 et 2) avec des réglages
différents, toujours à l'aveugle :

```bash
./essai_voix_2.sh        # dans le même dossier ./kit-voix (les voix y sont déjà) → ./kit-voix/tour2
```

Il compare le rythme (`--vits-noise-scale-w`, qui, trop haut, écourte ou « coupe » des mots), la variété
d'intonation (`--vits-noise-scale`), le débit (`--vits-length-scale`) et un nettoyage du texte (« … » remplacé
par « ... », point final ajouté). Même méthode : écoutez, notez dans `tour2/notes.txt`, puis ouvrez `tour2/cle.txt`.

## Tour 3 : Qwen3-TTS (à tester contre les meilleures voix Piper)

Si les voix Piper restent à 2 ou 3 sur 5, on essaie un modèle plus gros : **Qwen3-TTS** (Apache-2.0, français,
voix prédéfinies et voix « dessinées » par une description).

```bash
./essai_qwen3.sh              # dans ./kit-voix → ./kit-voix/tour3 ; 0.6B + 1.7B, plusieurs Go à télécharger
QUICK=1 ./essai_qwen3.sh      # seulement les 0.6B (≈ 1,2 Go, bien plus rapide)
BACKEND=rocm ./essai_qwen3.sh    # carte AMD (PyTorch ROCm, ~3 Go) ; sinon le processeur (lent)
./diag_gpu.sh                    # si PyTorch ne voit pas la carte : dit pourquoi
```

- Installe tout dans `kit-voix/venv-qwen3` (ou `venv-qwen3-rocm`), résultats dans `tour3` (ou `tour3-rocm`) (supprimable). Il faut SoX (`sudo apt install sox libsox-fmt-all`) ; Python 3.12 est installé par le script (via `uv`), sans toucher au Python du système.
- Mêmes règles d'écoute : lettres mélangées, `tour3/notes.txt`, puis `tour3/cle.txt` (qui donne aussi le temps de
  calcul : le rapport « x2,0 » veut dire 2 s de calcul pour 1 s de voix, donc trop lent pour du direct).
- Les deux voix Piper *upmc* du tour 1 sont mélangées aux lettres comme **références**, mais seulement pour les
  6 premières phrases (elles n'ont pas été générées pour les 2 dernières).
- Sur processeur c'est lent : le test juge la **qualité**, pas la vitesse. La vitesse réelle se mesure ensuite sur la
  carte graphique, une fois une voix retenue.
- **Non testé** : écrit sans pouvoir lancer PyTorch ici. Les noms de voix (`Aiden`, `Serena`, `Ryan`) viennent du
  dépôt officiel et sont des voix de langue maternelle anglaise ou chinoise qui parlent français : à l'oreille de
  dire si l'accent est acceptable. Une voix dessinée (instruction anglaise, texte français) évite ce problème.

**Carte AMD :** il faut être dans les groupes `render` et `video` (`sudo usermod -aG render,video $USER`, puis se
reconnecter). Les RX 7000 n'ont besoin d'aucun réglage ; une RX 6000 demande `HSA_OVERRIDE_GFX_VERSION=10.3.0`.

## Tour 4 : Supertonic 3 (rapide, sur processeur)

Le tour 3 a montré que Qwen3-TTS en Python n'est pas utilisable en direct : environ 4,6 s de calcul pour 1 s de voix,
**sur carte graphique comme sur processeur**, avec la carte à plein régime. Supertonic 3 est un modèle de 66 M de
paramètres, annoncé bien plus rapide que le temps réel sur processeur, avec le français.

```bash
./essai_supertonic.sh        # dans ./kit-voix (sherpa-onnx y est déjà) → ./kit-voix/tour4 ; ~130 Mo
STEPS=12 ./essai_supertonic.sh   # qualité plus fine (5 = plus vite)
```

`tour4/temps.txt` donne le calcul **et** la durée de voix de chaque phrase : un rapport nettement sous 1 veut dire
qu'on peut parler en direct sans carte graphique.

## Ménage

```bash
./menage.sh            # montre ce qui prend de la place, demande avant de supprimer chaque catégorie
./menage.sh --oui      # supprime tout sauf vos écoutes (phrases, notes, clés, temps)
./menage.sh --tout     # supprime tout, écoutes comprises
```

Il ne touche qu'à ce que le kit a créé : le dossier `kit-voix` (Python et PyTorch, voix, programme sherpa-onnx, vos
écoutes), le cache Hugging Face des modèles **Qwen3-TTS** seulement (vos autres modèles restent) et le cache MIOpen.
Il ne touche ni à votre Python, ni à `uv`, et refuse de travailler dans un dossier qui n'est pas celui du kit.
