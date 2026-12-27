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

/** A measure of an act: a number, or a text (one of `choices` when they are known). */
export interface Attribute {
  type: 'number' | 'text';
  label: LocalizedText;
  unit?: string;
  choices?: readonly string[];
  /** Values the game sends today, to offer in a form; another one may be written. */
  suggestions?: readonly string[];
}

export interface Act {
  label: LocalizedText;
  attributes: Record<string, Attribute>;
  /** It lasts, and can be put right (leave, slow down): a grace makes sense. */
  lasts: boolean;
  /** Everybody does it all day: a law on it must say when it is an offence. */
  common: boolean;
}

const YES_NO = ['yes', 'no'] as const;

const where = {
  zone: { type: 'text', suggestions: ['depot'], label: { en: 'Zone', fr: 'Zone' } },
  hour: { type: 'number', unit: 'h', label: { en: 'Local hour (0-24)', fr: 'Heure locale (0-24)' } },
  alarm: {
    type: 'text',
    choices: ['off', 'warning', 'during'],
    label: { en: 'Storm alarm', fr: 'Alarme de tempête' },
  },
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
      cost: { type: 'number', unit: 'credits', label: { en: 'Cost of the repair', fr: 'Coût de la réparation' } },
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
    attributes: { ...where, vehicle },
  },
  driving: {
    label: { en: 'Driving', fr: 'Conduire' },
    lasts: true,
    common: true,
    attributes: {
      ...where,
      vehicle,
      speed: { type: 'number', unit: 'km/h', label: { en: 'Speed', fr: 'Vitesse' } },
      lights: { type: 'text', choices: YES_NO, label: { en: 'Headlights on', fr: 'Phares allumés' } },
      load: { type: 'number', unit: '%', label: { en: 'Load, of the allowed payload', fr: 'Charge, sur la charge permise' } },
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
} as const satisfies Record<string, Act>;

export type ActCode = keyof typeof ACTS;
export const ACT_CODES = Object.keys(ACTS) as [ActCode, ...ActCode[]];

/** The attributes of an act, by name. */
export const attributesOf = (act: ActCode): Record<string, Attribute> => ACTS[act].attributes;
