
// Plain words for what the client reports.
import { t, tx } from './i18n';

const STATUS: Record<string, string> = {
  idle: tx('au repos'),
  at_home: tx('chez lui'),
  going_to_work: tx('part au travail'),
  at_work: tx('au travail'),
  going_home: tx('rentre chez lui'),
  going_to_meal: tx('va manger'),
  at_meal: tx('mange'),
  walking: tx('se promène'),
  talking: tx('discute'),
  driving: tx('conduit'),
  following: tx('suit quelqu’un'),
};

const ROLE: Record<string, string> = { storekeeper: tx('magasinier'), villager: tx('villageois') };

const GOAL: Record<string, string> = {
  manger: tx('aller manger'),
  dormir: tx('dormir'),
  bavarder: tx('bavarder'),
  flaner: tx('flâner'),
  repondre: tx('répondre à quelqu’un'),
  travailler: tx('travailler'),
  rejoindre: tx('retrouver quelqu’un'),
  aller_voir: tx('aller voir un lieu'),
};

export const status = (s: string | null) => (s ? (STATUS[s] ? t(STATUS[s]) : s.replace(/_/g, ' ')) : t('hors jeu'));
export const role = (r: string | undefined) => (r ? (ROLE[r] ? t(ROLE[r]) : r) : null);
export const goal = (g: string | null) => (g ? (GOAL[g] ? t(GOAL[g]) : g.replace(/_/g, ' ')) : null);

/** What an API error means for someone who does not read code. */
export function explain(e: unknown): string {
  const m = e instanceof Error ? e.message : String(e);
  if (/already named/.test(m)) return t('Ce nom est déjà pris par un autre PNJ.');
  if (/may hold \d+ NPCs/.test(m)) return t('Vous avez atteint le nombre maximum de PNJ de votre clé.');
  if (/letters, spaces, hyphens/.test(m)) return t('Le prénom et le nom ne peuvent contenir que des lettres, des espaces, des tirets ou des apostrophes.');
  if (/unknown or expired code/.test(m)) return t('Ce fichier de PNJ a expiré ou a déjà été utilisé : demandez un nouvel envoi.');
  if (/still used by/.test(m)) return t('Impossible de supprimer : encore utilisé ({v1}).', { v1: m.replace(/.*still used by: /, '') });
  if (/no dialogue '([^']+)'/.test(m)) return t('Le dialogue « {v1} » n\'existe pas.', { v1: m.match(/no dialogue '([^']+)'/)![1] });
  if (/its id is/.test(m)) return t('Le nom du dialogue ne correspond pas à son identifiant.');
  if (/Failed to fetch|NetworkError/.test(m)) return t('Le client ne répond pas. Est-il lancé ?');
  return t('Erreur : {m}', { m });
}
