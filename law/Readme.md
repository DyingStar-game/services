# Service law

Les **lois** des pouvoirs du jeu, les **infractions** des joueurs et leurs **conséquences**.

Une loi n'empêche jamais un geste : elle lui donne un coût. Le service ne connaît aucun pouvoir par son
nom : ARES n'est qu'un identifiant, comme le sera un pouvoir tenu par des joueurs.

Même pile et mêmes conventions que [`mission`](../mission/). Contrat HTTP : [`openapi.yaml`](./openapi.yaml).

## De quoi une loi est faite

| Partie | Ce qu'elle permet |
|---|---|
| **Acte** | `damage`, `parking`, `driving`, `presence`, `theft` (vol), `handling` (recel), `intrusion`, `return` (rapporter) : ce que le jeu voit vraiment |
| **Sujets** | les joueurs (par défaut), les citoyens simulés, ou les deux |
| **Conditions** | sur les mesures de l'acte (vitesse, phares, charge, heure locale, zone, alarme de tempête, type de véhicule, coût) et sur le joueur (compte, infractions et impayés sur 30 jours, appartenance, réputation par domaine) ; elles se combinent : **toutes**, **une au moins**, **sauf** |
| **Calculs** | comparer une mesure à une autre : « réparation supérieure à 10 % du compte » ; une amende peut suivre la richesse |
| **Lieux** | tous ceux du pouvoir, certains seulement, ou tous sauf certains ; on peut nommer un village ou un pouvoir entier en dessous |
| **Témoins** | `auto` (caméra), `guard` (garde) ; ce qu'un autre témoin voit est toléré |
| **Exemptions** | titulaire d'une autorisation, membre du pouvoir, corporation, joueur, réputation suffisante |
| **Délai** | le temps laissé pour réparer (partir, ralentir) |
| **Paliers** | ce que coûte la 1re infraction, la 2e, etc. : avertissement, amende (fixe et/ou selon une mesure), réputation ; pour un acte qui fait du bien (`return`), récompense et réputation gagnée ; un palier peut en cumuler jusqu'à cinq |
| **Essai** | `enforced: false` : tout est enregistré, rien n'est prélevé ni dit ; pour régler une loi avant de l'appliquer |

Exemples, sans une ligne de code : limite de vitesse à 10 crédits par km/h de trop, phares obligatoires la
nuit, couvre-feu sauf à la taverne, zone interdite sauf autorisation, abri obligatoire pendant l'alarme.

Un nouvel acte ou une nouvelle mesure s'ajoute dans `src/catalogue.ts` (et le jeu doit la signaler) ; une
nouvelle sanction ou exemption (la prison, par exemple), dans `src/rules.ts`. Le panneau d'administration
construit son formulaire à partir du catalogue.

## Les niveaux

Social tient la hiérarchie : commune → agglomération → département → région → pays → fédération. Dans un
village s'appliquent les lois de **tous** les pouvoirs au-dessus de lui, y compris de sa commune.

- Les lois **s'additionnent** : aucune n'annule celle d'un autre niveau, un village ne peut pas dispenser
  d'une loi fédérale. Chaque pouvoir touche ses propres amendes.
- Une autorisation vaut pour le pouvoir qui la donne. Appartenir à une commune, c'est aussi appartenir à son pays
  et à sa fédération.
- La hiérarchie est relue toutes les 5 minutes. Un village qui change de pays change de lois. Si Social ne
  répond pas, la dernière hiérarchie connue reste.

## Les autorisations

Un responsable donne une autorisation, désignée par un code (`transporteur`), et les lois la citent parmi leurs
exemptions. Son titulaire est une personne (joueur ou PNJ), une corporation, les citoyens d'un pouvoir, ceux qui y
tiennent une fonction (`office`), ou tous les citoyens simulés (`npcs`). Une personne ou une corporation nommée est
prévenue. Social ne connaît pas le métier des PNJ : on ne peut pas encore autoriser « les mineurs ».

## Le vol, le recel et les récompenses

- **Vol** : avec un délai, une caisse remise à sa place à temps ne coûte rien (une erreur de touche).
- **Recel** et **intrusion** : le jeu ne les rend possibles que là où une loi s'applique vraiment (`enforced`).
- **Récompense** : payée par la trésorerie du pouvoir, une seule fois, et seulement si elle peut la payer.
- **Après un redémarrage du jeu**, `GET /api/internal/laws` rend aussi les infractions encore réparables (`underWay`) :
  sans cela, un camion déplacé pendant l'arrêt serait puni.

## Les zones

Une condition sur `zone` cite soit un genre de lieu marqué dans les scènes du jeu (`depot` : le dépôt de chaque
village), soit un cercle de la carte, `poi:<id>` : un **POI de l'inventaire** tenu par un pouvoir, avec un rayon, dans un
village. Les narrateurs en dessinent depuis le panel (`/api/admin/zones`) ; ces POI sont publics, les joueurs les
voient sur leur carte. On peut être dans plusieurs zones à la fois.

L'inventaire reste le propriétaire des POI. Ce service en garde une copie relue chaque minute, et l'envoie au jeu avec
les lois (`zones`). Déplacer une zone citée par une loi en vigueur demande un responsable ; une zone citée ne se
supprime pas. La hauteur ne compte pas : un cercle se dessine sur une carte.

Les textes d'une loi sont rangés par langue (`LANGUAGES`, `src/catalogue.ts`) : une seule suffit, un joueur lit celle qui
existe en attendant la traduction.

## Les incohérences

La géométrie compte aussi : deux zones séparées ne sont jamais vraies ensemble, une zone dans une autre l'entraîne. Une
zone disparue est refusée ; une zone d'un village où la loi ne s'applique pas est signalée.

`POST /api/admin/laws/review` relit une loi en cours d'écriture, `GET /api/admin/laws/findings` toutes celles
qui existent. Le calcul est exact (`src/review.ts`), sauf pour des lois si compliquées que la recherche
s'arrête : il ne dit alors rien plutôt qu'une erreur.

| Refusé à l'écriture | |
|---|---|
| `never_met` | les conditions se contredisent : personne ne pourrait l'enfreindre |
| `everybody_guilty` | tout le monde l'enfreindrait |

| Signalé, sans bloquer | |
|---|---|
| `punished_twice` | une autre loi, de n'importe quel niveau, punit déjà le même acte |
| `impossible_to_obey` | on ne peut pas respecter deux lois à la fois |
| `exemption_undone`, `undoes_exemption` | ceux qu'une loi épargne sont punis par l'autre |
| `everybody_spared` | tous les coupables possibles sont exemptés |
| `dead_branch` | un des choix « une au moins » ne peut jamais servir |
| `milder_repeat` | la récidive coûte moins cher que la fois d'avant |
| `unknown_value`, `nobody_watches` | le jeu n'envoie pas cette valeur, ou n'a pas encore ce témoin |
| `unknown_place`, `applies_nowhere` | un lieu hors du pouvoir, ou aucun lieu |

## Comment ça marche

1. Le simulateur donne les lieux de chaque pouvoir et leur commune (`PUT /api/internal/authorities/{id}/places`).
2. Un narrateur écrit une loi (`POST /api/admin/laws`), après l'avoir essayée sur un exemple
   (`/laws/preview`).
3. Le jeu lit ce qu'il doit surveiller (`GET /api/internal/laws`) et signale un **fait**
   (`POST /api/internal/offences`). C'est le service qui juge, loi par loi. Le jeu ne connaît pas ce qui
   touche au joueur : il reçoit des conditions sans cette partie, jamais plus strictes que les vraies.
4. S'il y a un délai, le joueur est averti. Quand la situation cesse (`/offences/cleared`), l'infraction est
   abandonnée.
5. Le délai passé, l'amende est prélevée et versée au pouvoir. Ce qui ne peut pas être payé est perdu en
   réputation (domaine `divers`).
6. Un narrateur peut gracier : l'argent et la réputation sont rendus.

## Règles tenues par le code

- **Jamais rétroactif** : une loi ne commence pas dans le passé, et un fait est jugé par la loi en vigueur
  quand il a eu lieu. L'infraction garde ce qu'elle coûte.
- **Rien ne s'efface** : modifier une loi crée une version, l'abroger la termine.
- **Une loi ne peut pas rendre tout le monde coupable** : `driving` et `presence` exigent une condition.
- **Jamais payé deux fois** : chaque mouvement porte une clé, et le montant est écrit avant le débit.
- **Réputation** : `social` n'a pas de clé contre les doublons. L'infraction est donc close *avant* le
  retrait : une panne à cet instant fait perdre la sanction, jamais la doubler.
- **Jamais jugé à l'aveugle** : si `social` ou `economie` ne répond pas pour une condition ou une exemption, le jeu doit resignaler.
- **Plafond** par infraction (`LAW_MAX_FINE`) et arrêt général (`LAW_SETTLE_INTERVAL_SECONDS=0`).

## Lancer et tester

```bash
cp .env.example .env
docker compose -f docker/docker-compose.yml --env-file .env up   # API + postgres
pnpm test                                                        # base en mémoire
TEST_DATABASE_URL=postgres://… pnpm test                         # vraie base JETABLE : elle est vidée
```

## Droits Keycloak

| Qui | Rôle |
|---|---|
| Le jeu | `law:report` (signaler), `law:read` |
| Le simulateur | `law:jurisdiction:write`, `law:report` |
| Un narrateur | `narrator` : écrit des lois **à l'essai** |
| Un responsable narration | `narration_lead` : applique les lois, gracie, donne les autorisations (`admin` et `supervisor` aussi) |
| `svc-law`, ce service | `economie:wallet:read`, `economie:wallet:debit`, `economie:wallet:credit`, `economie:politics:manage`, `social:standing:write`, `social:notify:write`, `social:profile:read`, `social:corporation:read`, `social:politics:read`, `inventory:read`, `inventory:poi:manage` |
