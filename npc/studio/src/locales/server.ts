// Texts the client sends in French (`GET /api/minds/catalog`, `/api/definitions/catalog`):
// the studio translates them as its own (`t(label)`). Listed here so that their
// translation is checked like the others.
import { tx } from '../i18n';

export const SERVER_TEXTS = [
  tx('un besoin (0 à 100)'),
  tx('un trait de caractère (0 à 1)'),
  tx("quelqu'un est près (npc, player)"),
  tx('un autre PNJ vient lui parler'),
  tx("l'heure de sa planète"),
  tx('son emploi du temps dit…'),
  tx('il est à un lieu'),
  tx('il a ce rôle'),
  tx('un fait (posé par un dialogue, une étape)'),
  tx('il a promis ce but'),
  tx('son argent'),
  tx('il possède ce bien'),
];
