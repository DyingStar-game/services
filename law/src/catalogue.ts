/**
 * What a law can be made of. The acts are what the game really sees, with the measures it takes of
 * them: a law puts conditions on those measures, so most new laws need no code.
 *
 * To let laws bear on something new, add an act or an attribute here and have the game report it; the
 * admin panel draws its form from this catalogue.
 */
import type { LocalizedText } from './db/schema/index.js';

/** Who may note an offence: the game itself (a camera, a sensor), or a guard who saw it. */
export const DETECTIONS = ['auto', 'guard'] as const;
export type Detection = (typeof DETECTIONS)[number];
/** The witnesses the game has today. A law may name the others: it waits for them. */
export const ACTIVE_DETECTIONS: readonly Detection[] = ['auto'];

/** Domains of the character standing, as Social knows them. */
export const STANDING_DOMAINS = ['delivery', 'transport', 'mining', 'exploration', 'divers'] as const;
/** Where the unpaid part of a fine is taken from. */
export const UNPAID_DOMAIN = 'divers';

/** The languages the words of a law can be written in: add one here, and forms offer it. */
export const LANGUAGES = ['en', 'fr'] as const;

/** A measure of an act: a number, or a text (one of `choices` when they are known). */
export interface Attribute {
  type: 'number' | 'text';
  label: LocalizedText;
  unit?: string;
  choices?: readonly string[];
  /** Values the game sends today, to offer in a form; another one may be written. */
  suggestions?: readonly string[];
  /** The bounds a number never leaves. */
  min?: number;
  max?: number;
  /**
   * Its values are zones: a kind of place the game marks (`suggestions`), or a point of interest of the
   * inventory, `poi:<id>`. One may be in several at once, or in none.
   */
  zones?: true;
  /** `player`: about who acts, worked out by this service; the game never sends it. */
  about?: 'player';
}

export interface Act {
  label: LocalizedText;
  attributes: Record<string, Attribute>;
  /** It lasts, and can be put right (leave, slow down): a grace makes sense. */
  lasts: boolean;
  /** Everybody does it all day: a law on it must say when it is an offence. */
  common: boolean;
  /** It does good: a law on it rewards, and punishes nobody. */
  good?: true;
}

const YES_NO = ['yes', 'no'] as const;

const where = {
  zone: { type: 'text', zones: true, suggestions: ['depot'], label: { en: 'Zone', fr: 'Zone' } },
  hour: { type: 'number', min: 0, max: 24, unit: 'h', label: { en: 'Local hour (0-24)', fr: 'Heure locale (0-24)' } },
  alarm: {
    type: 'text',
    choices: ['off', 'warning', 'during'],
    label: { en: 'Storm alarm', fr: 'Alarme de tempête' },
  },
} as const satisfies Record<string, Attribute>;

/** Who a law may bear on: the players, the simulated citizens. */
export const SUBJECTS = ['player', 'npc'] as const;
export type Subject = (typeof SUBJECTS)[number];

const whose = {
  type: 'text',
  choices: ['self', 'other', 'nobody'],
  label: { en: 'Whose vehicle (its plate)', fr: 'À qui est le véhicule (sa plaque)' },
} as const satisfies Attribute;

const goods = {
  goods: {
    type: 'text',
    suggestions: ['ore.gold', 'ingot.gold', 'ore.iron', 'ingot.iron'],
    label: { en: 'Goods', fr: 'Marchandise' },
  },
  kg: { type: 'number', min: 0, unit: 'kg', label: { en: 'Weight of the goods', fr: 'Poids de la marchandise' } },
} as const satisfies Record<string, Attribute>;

const vehicle = {
  type: 'text',
  suggestions: ['truck', 'spaceship'],
  label: { en: 'Vehicle type', fr: 'Type de véhicule' },
} as const satisfies Attribute;

export const ACTS = {
  damage: {
    label: { en: 'Damaging something', fr: 'Dégrader un objet' },
    lasts: false,
    common: false,
    attributes: {
      cost: { type: 'number', min: 0, unit: 'credits', label: { en: 'Cost of the repair', fr: 'Coût de la réparation' } },
      object: {
        type: 'text',
        suggestions: ['truck', 'spaceship', 'container', 'crate', 'pallet', 'pallet_transporter', 'lamppost'],
        label: { en: 'Damaged object', fr: 'Objet dégradé' },
      },
    },
  },
  parking: {
    label: { en: 'Leaving a vehicle', fr: 'Laisser un véhicule' },
    lasts: true,
    common: false,
    attributes: { ...where, vehicle, owner: whose },
  },
  driving: {
    label: { en: 'Driving', fr: 'Conduire' },
    lasts: true,
    common: true,
    attributes: {
      ...where,
      vehicle,
      owner: whose,
      speed: { type: 'number', min: 0, unit: 'km/h', label: { en: 'Speed', fr: 'Vitesse' } },
      lights: { type: 'text', choices: YES_NO, label: { en: 'Headlights on', fr: 'Phares allumés' } },
      load: { type: 'number', min: 0, unit: '%', label: { en: 'Load, of the allowed payload', fr: 'Charge, sur la charge permise' } },
    },
  },
  presence: {
    label: { en: 'Being there', fr: 'Être présent' },
    lasts: true,
    common: true,
    attributes: {
      ...where,
      on_foot: { type: 'text', choices: YES_NO, label: { en: 'On foot', fr: 'À pied' } },
    },
  },
  theft: {
    label: { en: 'Stealing goods', fr: 'Voler une marchandise' },
    // Put back where it was in time, it is no theft: a wrong key is forgiven.
    lasts: true,
    common: false,
    attributes: {
      ...where,
      ...goods,
      from: {
        type: 'text',
        choices: ['warehouse', 'vehicle'],
        label: { en: 'Taken from', fr: 'Prise dans' },
      },
      reserved: { type: 'text', choices: YES_NO, label: { en: 'Kept for a transport', fr: 'Réservée à un transport' } },
    },
  },
  handling: {
    label: { en: 'Selling goods that are not theirs', fr: 'Écouler une marchandise qui n’est pas à soi' },
    lasts: false,
    common: false,
    attributes: {
      ...where,
      ...goods,
      stolen: { type: 'text', choices: YES_NO, label: { en: 'Known as stolen', fr: 'Signalée volée' } },
    },
  },
  intrusion: {
    label: { en: 'Using the things of somebody’s home', fr: 'Fouiller chez quelqu’un' },
    lasts: false,
    common: false,
    attributes: {
      ...where,
      object: {
        type: 'text',
        choices: ['door', 'drawer', 'bed', 'other'],
        label: { en: 'What was used', fr: 'Ce qui a été utilisé' },
      },
    },
  },
  return: {
    label: { en: 'Bringing back lost goods', fr: 'Rapporter une marchandise perdue' },
    lasts: false,
    common: false,
    good: true,
    attributes: {
      ...where,
      ...goods,
      state: {
        type: 'text',
        choices: ['stolen', 'abandoned'],
        label: { en: 'It was', fr: 'Elle était' },
      },
    },
  },
} as const satisfies Record<string, Act>;

export type ActCode = keyof typeof ACTS;
export const ACT_CODES = Object.keys(ACTS) as [ActCode, ...ActCode[]];

/** How far back (days) the past of a player is looked at. */
export const PAST_DAYS = 30;

/** What is known of who acts, whatever the act. Worked out when a fact is judged. */
export const PLAYER = {
  balance: {
    type: 'number', min: 0, unit: 'credits', about: 'player',
    label: { en: 'Their account', fr: 'Son compte' },
  },
  offences: {
    type: 'number', min: 0, about: 'player',
    label: { en: `Their offences against this power (${PAST_DAYS} days)`, fr: `Ses infractions envers ce pouvoir (${PAST_DAYS} jours)` },
  },
  unpaid: {
    type: 'number', min: 0, unit: 'credits', about: 'player',
    label: { en: `Their unpaid fines (${PAST_DAYS} days)`, fr: `Ses amendes impayées (${PAST_DAYS} jours)` },
  },
  member: {
    type: 'text', choices: YES_NO, about: 'player',
    label: { en: 'Belongs to this power', fr: 'Appartient à ce pouvoir' },
  },
  corporation: {
    type: 'text', choices: YES_NO, about: 'player',
    label: { en: 'Belongs to a corporation', fr: 'Appartient à une corporation' },
  },
  standing_delivery: { type: 'number', about: 'player', label: { en: 'Standing in delivery', fr: 'Réputation en livraison' } },
  standing_transport: { type: 'number', about: 'player', label: { en: 'Standing in transport', fr: 'Réputation en transport' } },
  standing_mining: { type: 'number', about: 'player', label: { en: 'Standing in mining', fr: 'Réputation en minage' } },
  standing_exploration: { type: 'number', about: 'player', label: { en: 'Standing in exploration', fr: 'Réputation en exploration' } },
  standing_divers: { type: 'number', about: 'player', label: { en: 'General standing', fr: 'Réputation générale' } },
} as const satisfies Record<string, Attribute>;

export type PlayerAttribute = keyof typeof PLAYER;
export const isPlayerAttribute = (name: string): name is PlayerAttribute => Object.hasOwn(PLAYER, name);

/** Whether an act is one a law rewards. */
export const isGood = (act: ActCode): boolean => 'good' in ACTS[act];
/** The acts a law rewards. */
export const GOOD_ACTS = ACT_CODES.filter(isGood);

/** What a law on an act can look at: the measures of the act, and who acts. */
export const attributesOf = (act: ActCode): Record<string, Attribute> => ({ ...ACTS[act].attributes, ...PLAYER });
