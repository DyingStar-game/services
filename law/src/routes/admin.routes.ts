/**
 * Admin API, mounted at `/api/admin` behind `playerAuth`: the narrators write the laws.
 */
import { Router, type IRouter } from 'express';

import { asyncHandler } from '../lib/asyncHandler.js';
import { requireLawEditor, requirePlayer } from '../middleware/auth.js';
import { validate } from '../middleware/validate.js';
import { amendLaw, createLaw, listLaws, repealLaw } from '../services/laws.service.js';
import { listOffences } from '../services/offences.service.js';
import { amendLawBody, createLawBody, idParams, lawsQuery, offencesQuery } from './schemas.js';

export const adminRoutes: IRouter = Router();

adminRoutes.use(requireLawEditor);

const pageOf = (query: Record<string, unknown>) => ({ limit: Number(query.limit), offset: Number(query.offset) });

/** GET /laws?authorityId=&lineId= — Every version of the laws, the newest first. */
adminRoutes.get(
  '/laws',
  validate(lawsQuery, 'query'),
  asyncHandler(async (req, res) => {
    res.json(await listLaws(req.query as { authorityId?: string; lineId?: string }, pageOf(req.query)));
  }),
);

/** POST /laws — Writes a law. */
adminRoutes.post(
  '/laws',
  validate(createLawBody),
  asyncHandler(async (req, res) => {
    const { startsAt, ...content } = req.body;
    res.status(201).json(await createLaw(content, requirePlayer(req).id, startsAt));
  }),
);

/** PATCH /laws/:id — Amends a law: answers its new version. */
adminRoutes.patch(
  '/laws/:id',
  validate(idParams, 'params'),
  validate(amendLawBody),
  asyncHandler(async (req, res) => {
    res.json(await amendLaw(req.params.id, req.body, requirePlayer(req).id));
  }),
);

/** POST /laws/:id/repeal — Ends a law now. */
adminRoutes.post(
  '/laws/:id/repeal',
  validate(idParams, 'params'),
  asyncHandler(async (req, res) => {
    res.json(await repealLaw(req.params.id, requirePlayer(req).id));
  }),
);

/** GET /offences?playerId=&authorityId=&status= — The offences, the newest first. */
adminRoutes.get(
  '/offences',
  validate(offencesQuery, 'query'),
  asyncHandler(async (req, res) => {
    res.json(await listOffences(req.query, pageOf(req.query)));
  }),
);
