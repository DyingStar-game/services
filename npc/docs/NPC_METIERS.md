# Métiers des PNJ : le contrat

Un métier n'existe que si le jeu le permet. Avant d'écrire une ligne, on remplit ce
contrat ; s'il reste une case que le jeu ne remplit pas, le métier attend.

## Le contrat

| Case | Ce qu'on écrit |
|---|---|
| **Gameplay** | Ce que fait un joueur qui exerce ce métier, en une phrase |
| **Actes** | Les actes de la gateway utilisés (`gateway/act.rs` : `GoTo`, `Interact`, `KioskSpawn`, `ClaimReception`…) |
| **Compétences** | Les compétences de véhicule (`gateway/skill.rs` : `Enter`, `Engine`, `Drive`, `Brake`), et si le jeton doit accorder les véhicules |
| **Services** | Les appels aux services du jeu (`social`, `economie`, `inventory`, `market`, `mission`) et leurs droits (lecture ou écriture) |
| **Lieux** | Les lieux du monde qu'il lui faut (`config/world/`, `design/`), et ce que la gateway en transmet (`gateway/view.rs`, `NEAR_PROPS`) |
| **Gabarit** | Le fichier `config/client/<métier>.yaml` : profil d'actions, outils du modèle, personnalité |
| **Test** | Le test qui prouve la chaîne, sans le jeu quand c'est possible |

## Ce qui existe

| Métier | Gameplay | Actes et services | Gabarit |
|---|---|---|---|
| Villageois | Se promène, bavarde, tient ses promesses | `GoTo`, `Say` ; Social (amitié) | `config/client/villager.yaml` |
| Guide | Suit un joueur et lui montre les bâtiments | `GoTo`, `Say` | `config/client/guide.yaml` |
| Magasinier | Reçoit et range les caisses d'un dépôt | `Interact`, `ClaimReception`, `ReleaseReception`, `GoTo` | `config/roles.yaml` (`storekeeper`) |

## Ce qui attend, et ce qui bloque

| Métier | Ce qui existe | Ce qui manque côté jeu |
|---|---|---|
| Transporteur de cargaison | Conduite du camion du garage à l'usine (`actions/drive_to_factory.rs`) | Essayé en jeu le 27 décembre 2026 (M0056) : le PNJ entre au garage par la porte de la travée et atteint la borne, qui refuse le camion tant que quelqu'un est dans la travée ; dès qu'il vise le côté de la borne, il cale au milieu de la travée, cause inconnue (le maillage de marche passe, rien autour de lui). L'action reste donc hors du registre (`actions/registry.rs`) ; aucune action de chargement ni de déchargement d'un camion |
| Taxi | Montée comme passager (`Skill::Enter { passenger }`), conduite vers un village (`Skill::Drive`) | Même blocage : la conduite par un PNJ ; et une règle de paiement (un virement de joueur par l'économie suffirait, que le PNJ vérifie dans son solde) |
| Mineur | — | Une action de minage |

Dès que le jeu laisse conduire un PNJ, le taxi est le plus court à écrire : les compétences
et la perception des sièges existent déjà ; il reste le gabarit, la phrase de prix dans la
personnalité et un test.
