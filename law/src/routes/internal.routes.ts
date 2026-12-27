/**
 * Internal API, mounted at `/api/internal` behind `serviceAuth`: the game reports what it sees, the
 * simulator says who governs what.
 */
import { Router, type IRouter } from 'express';

import { asyncHandler } from '../lib/asyncHandler.js';
import { requireServiceRole, SERVICE_ROLES } from '../middleware/auth.js';
import { validate } from '../middleware/validate.js';
import { lawsOfPlace, setJurisdiction } from '../services/laws.service.js';
import { cleared, report } from '../services/offences.service.js';
import { clearedBody, factBody, jurisdictionBody, placeParams, placeQuery } from './schemas.js';

export const internalRoutes: IRouter = Router();

/** PUT /jurisdictions/:placeId — The power that governs a place. */
internalRoutes.put(
  '/jurisdictions/:placeId',
  requireServiceRole(SERVICE_ROLES.jurisdictionWrite),
  validate(placeParams, 'params'),
  validate(jurisdictionBody),
  asyncHandler(async (req, res) => {
    res.json(await setJurisdiction(req.params.placeId, req.body.authorityId, req.body.name));
  }),
);

/** GET /laws?placeId= — The laws of a place, in force or announced. */
internalRoutes.get(
  '/laws',
  requireServiceRole(SERVICE_ROLES.read),
  validate(placeQuery, 'query'),
  asyncHandler(async (req, res) => {
    res.json({ items: await lawsOfPlace(String(req.query.placeId)) });
  }),
);

/** POST /offences — A fact. Answers `{offence}`, or `{offence: null, reason}` when no law is broken. */
internalRoutes.post(
  '/offences',
  requireServiceRole(SERVICE_ROLES.report),
  validate(factBody),
  asyncHandler(async (req, res) => {
    res.json(await report(req.body));
  }),
);

/** POST /offences/cleared — An object no longer offends: its offences in their grace are dropped. */
internalRoutes.post(
  '/offences/cleared',
  requireServiceRole(SERVICE_ROLES.report),
  validate(clearedBody),
  asyncHandler(async (req, res) => {
    res.json({ dropped: await cleared(req.body.kind, req.body.objectId) });
  }),
);
