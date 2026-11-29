// Texts the client sends in French (`GET /api/minds/catalog`, `/api/definitions/catalog`):
// the studio translates them as its own (`t(label)`). Listed here so that their
// translation is checked like the others.
import { tx } from '../i18n';

export const SERVER_TEXTS = [
  tx('server.needInput'),
  tx('server.traitInput'),
  tx('server.someoneNearNpcPlayer'),
  tx('server.anotherNpcComesTalk'),
  tx('server.planetHour'),
  tx('server.timetableSays'),
  tx('server.place'),
  tx('server.hasRole'),
  tx('server.factSetDialogueStep'),
  tx('server.promisedGoal'),
  tx('server.money'),
  tx('server.ownsGood'),
];
