/**
 * Message catalogs (law). Same convention as the other services:
 * - `en`/`fr`: templates built at construction time through `t()`;
 * - `frCodeMessages`: French override of an error code whose every site shares one text.
 * Technical identifiers (codes, kinds, field names) are never translated.
 */
import { currentLang, type Lang } from './lang.js';

/** English source templates. */
export const en = {
  'not_found.zone': 'Zone {id} not found',
  'law.unknown_zone': 'These conditions name a zone that no longer exists, or out of the reach of this power',
  'zone.out_of_place': 'A zone stands within its village, and is no wider',
  'zone.not_governed': 'This power does not govern this place, or the place is not on the map yet',
  'zone.not_drawn': 'This zone belongs to the game: draw another one',
  'zone.in_use': 'A law still names this zone: change the law first',
  'not_found.law': 'Law {id} not found',
  'not_found.authorization': 'Authorization {id} not found, or already revoked',
  'not_found.offence': 'Offence {id} not found',
  'offence.not_pardonable': 'Offence {id} is closed, or being settled right now',
  'offence.treasury_short': 'The power cannot pay the fine back',
  'law.lead_required': 'Only a narration lead puts a law in force, or changes one that is: write it on trial',
  'law.superseded': 'Law {id} was already amended or repealed: change its current version',
  'law.starts_in_past': 'A law cannot apply to the past: startsAt is before now',
  'law.ends_before_start': 'endsAt must be after startsAt',
  'law.fine_too_high': 'A fine cannot exceed {max}',
  'law.never_met': 'These conditions can never be met together: nobody could break this law',
  'law.everybody_guilty': 'These conditions are always met: everybody would break this law, say when it is an offence',
  'auth.missing_bearer': 'Missing bearer token',
  'auth.bad_subject': 'Token has no usable subject',
  'auth.invalid_token': 'Invalid token',
  'auth.missing_service_token': 'Missing service token',
  'auth.invalid_service_token': 'Invalid service token',
  'auth.not_service': 'Not authenticated as a service',
  'auth.not_authenticated': 'Not authenticated',
  'auth.requires_role': 'Requires role {role}',
  'auth.service_bad_subject': 'Service token has no usable subject',
  'auth.service_account_token': 'Token is not issued to a service account',
  'auth.requires_service_role': 'Requires service role {role}',
} as const;

/** Keys of the catalog (typed from the English source). */
export type MessageKey = keyof typeof en & string;

/** French pairs: TypeScript enforces full coverage of `en`. */
export const fr: Record<MessageKey, string> = {
  'not_found.zone': 'Zone {id} introuvable',
  'law.unknown_zone': "Ces conditions citent une zone qui n'existe plus, ou hors de portée de ce pouvoir",
  'zone.out_of_place': "Une zone se place dans son village, et n'est pas plus large que lui",
  'zone.not_governed': "Ce pouvoir ne gouverne pas ce lieu, ou le lieu n'est pas encore sur la carte",
  'zone.not_drawn': 'Cette zone vient du jeu : dessinez-en une autre',
  'zone.in_use': "Une loi cite encore cette zone : changez d'abord la loi",
  'not_found.law': 'Loi {id} introuvable',
  'not_found.authorization': 'Autorisation {id} introuvable, ou déjà retirée',
  'not_found.offence': 'Infraction {id} introuvable',
  'offence.not_pardonable': "L'infraction {id} est close, ou en cours de règlement",
  'offence.treasury_short': "Le pouvoir ne peut pas rembourser l'amende",
  'law.lead_required': "Seul un responsable narration applique une loi ou change une loi appliquée : écrivez-la à l'essai",
  'law.superseded': 'La loi {id} a déjà été modifiée ou abrogée : changez sa version en vigueur',
  'law.starts_in_past': "Une loi ne s'applique pas au passé : startsAt est antérieur à maintenant",
  'law.ends_before_start': 'endsAt doit être après startsAt',
  'law.fine_too_high': 'Une amende ne peut pas dépasser {max}',
  'law.never_met': 'Ces conditions ne sont jamais réunies ensemble : personne ne pourrait enfreindre cette loi',
  'law.everybody_guilty': "Ces conditions sont toujours réunies : tout le monde enfreindrait cette loi, dites quand c'est une infraction",
  'auth.missing_bearer': 'Token Bearer manquant',
  'auth.bad_subject': "Le token n'a pas de sujet exploitable",
  'auth.invalid_token': 'Token invalide',
  'auth.missing_service_token': 'Token de service manquant',
  'auth.invalid_service_token': 'Token de service invalide',
  'auth.not_service': 'Non authentifié en tant que service',
  'auth.not_authenticated': 'Non authentifié',
  'auth.requires_role': 'Requiert le rôle {role}',
  'auth.service_bad_subject': "Le token de service n'a pas de sujet exploitable",
  'auth.service_account_token': "Le token n'est pas émis pour un compte de service",
  'auth.requires_service_role': 'Requiert le rôle de service {role}',
};

/** French overrides by error code. */
export const frCodeMessages: Record<string, string> = {
  INVALID_JSON: 'Corps JSON mal formé',
  INTERNAL_ERROR: 'Erreur interne du serveur',
};

/** Replaces the `{name}` placeholders present in `params`. */
export function interpolate(template: string, params?: Record<string, string | number>): string {
  if (!params) return template;
  return template.replace(/\{(\w+)\}/g, (match, name: string) =>
    Object.hasOwn(params, name) ? String(params[name]) : match,
  );
}

/** Message of a key in the request's language (default `en`). */
export function t(key: MessageKey, params?: Record<string, string | number>): string {
  return interpolate(currentLang() === 'fr' ? fr[key] : en[key], params);
}

/** French override for an error code, or null (none, or the request is not French). */
export function localizedCodeMessage(
  lang: Lang | undefined,
  code: string,
  params?: Record<string, string | number>,
): string | null {
  if (lang !== 'fr') return null;
  const template = frCodeMessages[code];
  return template ? interpolate(template, params) : null;
}
