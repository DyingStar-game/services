/**
 * Internal API, mounted at `/api/internal` behind `serviceAuth`: the game reports what it sees, the
 * simulator says who governs what.
 */
import { Router, type IRouter } from 'express';

import { asyncHandler } from '../lib/asyncHandler.js';
import { requireServiceRole, SERVICE_ROLES } from '../middleware/auth.js';
import { validate } from '../middleware/validate.js';
import { conditionsForGame } from '../rules.js';
import { lawsInForce, setPlaces } from '../services/laws.service.js';
import { territory } from '../services/powers.service.js';
import { circlesIn, zoneMap } from '../services/zones.service.js';
import { cleared, report, underWay } from '../services/offences.service.js';
import { authorityParams, clearedBody, factBody, placesBody, placesQuery } from './schemas.js';

export const internalRoutes: IRouter = Router();

/** PUT /authorities/:authorityId/places — All the places a power governs. */
internalRoutes.put(
  '/authorities/:authorityId/places',
  requireServiceRole(SERVICE_ROLES.jurisdictionWrite),
  validate(authorityParams, 'params'),
  validate(placesBody),
  asyncHandler(async (req, res) => {
    await setPlaces(req.params.authorityId, req.body.name, req.body.places);
    res.json({ places: req.body.places.length });
  }),
);

/** GET /laws?placeIds=a,b — What the game must watch in these places: `{places: {id: [law]}, zones: {id: [circle]}, underWay: [offence]}`. */
internalRoutes.get(
  '/laws',
  requireServiceRole(SERVICE_ROLES.read),
  validate(placesQuery, 'query'),
  asyncHandler(async (req, res) => {
    const inForce = await lawsInForce(req.query.placeIds as unknown as string[], new Date());
    const places = Object.fromEntries(
      [...inForce].map(([placeId, found]) => [
        placeId,
        found.map((l) => ({ lineId: l.lineId, act: l.act, detections: l.detections, conditions: conditionsForGame(l.conditions), graceMinutes: l.graceMinutes, subjects: l.subjects, enforced: l.enforced })),
      ]),
    );
    const map = await zoneMap((await territory()).places);
    const zones = Object.fromEntries(
      [...inForce].map(([placeId, found]) => [placeId, circlesIn(map, placeId, found.map((l) => l.conditions))]),
    );
    res.json({ places, zones, underWay: await underWay([...inForce.keys()]) });
  }),
);

/** POST /offences — A fact, judged under every law on it: `{offences, spared}`. */
internalRoutes.post(
  '/offences',
  requireServiceRole(SERVICE_ROLES.report),
  validate(factBody),
  asyncHandler(async (req, res) => {
    res.json(await report(req.body));
  }),
);

/** POST /offences/cleared — What lasted is over: the offences in their grace are dropped. */
internalRoutes.post(
  '/offences/cleared',
  requireServiceRole(SERVICE_ROLES.report),
  validate(clearedBody),
  asyncHandler(async (req, res) => {
    res.json({ dropped: await cleared(req.body.act, req.body.objectId, req.body.lineId, req.body.endedAt) });
  }),
);
