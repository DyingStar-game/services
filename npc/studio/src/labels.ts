// Plain words for what the client reports.

const STATUS: Record<string, string> = {
  idle: 'au repos',
  at_home: 'chez lui',
  going_to_work: 'part au travail',
  at_work: 'au travail',
  going_home: 'rentre chez lui',
  going_to_meal: 'va manger',
  at_meal: 'mange',
  walking: 'se promène',
  talking: 'discute',
  driving: 'conduit',
  following: 'suit quelqu’un',
};

const ROLE: Record<string, string> = { storekeeper: 'magasinier', villager: 'villageois' };

const GOAL: Record<string, string> = {
  manger: 'aller manger',
  dormir: 'dormir',
  bavarder: 'bavarder',
  flaner: 'flâner',
  repondre: 'répondre à quelqu’un',
  travailler: 'travailler',
  rejoindre: 'retrouver quelqu’un',
  aller_voir: 'aller voir un lieu',
};

export const status = (s: string | null) => (s ? (STATUS[s] ?? s.replace(/_/g, ' ')) : 'hors jeu');
export const role = (r: string | undefined) => (r ? (ROLE[r] ?? r) : null);
export const goal = (g: string | null) => (g ? (GOAL[g] ?? g.replace(/_/g, ' ')) : null);

/** What an API error means for someone who does not read code. */
export function explain(e: unknown): string {
  const m = e instanceof Error ? e.message : String(e);
  if (/already named/.test(m)) return 'Ce nom est déjà pris par un autre PNJ.';
  if (/may hold \d+ NPCs/.test(m)) return 'Vous avez atteint le nombre maximum de PNJ de votre clé.';
  if (/letters, spaces, hyphens/.test(m)) return 'Le prénom et le nom ne peuvent contenir que des lettres, des espaces, des tirets ou des apostrophes.';
  if (/unknown or expired code/.test(m)) return 'Ce fichier de PNJ a expiré ou a déjà été utilisé : demandez un nouvel envoi.';
  if (/still used by/.test(m)) return `Impossible de supprimer : encore utilisé (${m.replace(/.*still used by: /, '')}).`;
  if (/no dialogue '([^']+)'/.test(m)) return `Le dialogue « ${m.match(/no dialogue '([^']+)'/)![1]} » n'existe pas.`;
  if (/its id is/.test(m)) return 'Le nom du dialogue ne correspond pas à son identifiant.';
  if (/Failed to fetch|NetworkError/.test(m)) return 'Le client ne répond pas. Est-il lancé ?';
  return `Erreur : ${m}`;
}
