/**
 * Admin API, mounted at `/api/admin` behind `playerAuth`: the narrators write the laws, the leads put them
 * in force.
 */
import { Router, type IRouter, type Request } from 'express';

import { ACT_CODES, ACTIVE_DETECTIONS, ACTS, attributesOf, DETECTIONS, LANGUAGES, STANDING_DOMAINS } from '../catalogue.js';
import { env } from '../config/env.js';
import { asyncHandler } from '../lib/asyncHandler.js';
import { isLead, requireLead, requireNarration, requirePlayer } from '../middleware/auth.js';
import { validate } from '../middleware/validate.js';
import { fineOf, meets, standingLosses, stepOf } from '../rules.js';
import {
  amendLaw,
  checkRules,
  createLaw,
  getLaw,
  listJurisdictions,
  listLaws,
  repealLaw,
  reviewAll,
  reviewLaw,
} from '../services/laws.service.js';
import { figuresOf, listOffences, pardon } from '../services/offences.service.js';
import { grantPermit, listPermits, revokePermit } from '../services/permits.service.js';
import { listPowers } from '../services/powers.service.js';
import { drawZone, listZones, moveZone, removeZone } from '../services/zones.service.js';
import {
  amendLawBody,
  createLawBody,
  drawZoneBody,
  idParams,
  lawsQuery,
  moveZoneBody,
  offencesQuery,
  permitBody,
  permitsQuery,
  previewBody,
  reviewBody,
} from './schemas.js';

export const adminRoutes: IRouter = Router();

adminRoutes.use(requireNarration);

const authorOf = (req: Request) => ({ id: requirePlayer(req).id, lead: isLead(requirePlayer(req)) });
const pageOf = (query: Record<string, unknown>) => ({ limit: Number(query.limit), offset: Number(query.offset) });

/** GET /catalogue — What a law can be made of; a form is drawn from it. */
adminRoutes.get('/catalogue', (_req, res) => {
  res.json({
    acts: Object.fromEntries(ACT_CODES.map((code) => [code, { ...ACTS[code], attributes: attributesOf(code) }])),
    detections: DETECTIONS.map((code) => ({ code, active: ACTIVE_DETECTIONS.includes(code) })),
    standingDomains: STANDING_DOMAINS,
    maxFine: env.law.maxFine,
    languages: LANGUAGES,
  });
});

/** GET /jurisdictions — Every governed place and its power. */
adminRoutes.get(
  '/jurisdictions',
  asyncHandler(async (_req, res) => {
    res.json({ items: await listJurisdictions() });
  }),
);

/** GET /powers — The powers of every level, and how many places their laws reach. */
adminRoutes.get(
  '/powers',
  asyncHandler(async (_req, res) => {
    res.json({ items: await listPowers() });
  }),
);

/** GET /zones — The zones laws can name, on the ground of their places. */
adminRoutes.get(
  '/zones',
  asyncHandler(async (_req, res) => {
    res.json(await listZones());
  }),
);

/** POST /zones — Draws a zone: a point of interest of the power, which players see on their map. */
adminRoutes.post(
  '/zones',
  validate(drawZoneBody),
  asyncHandler(async (req, res) => {
    res.status(201).json(await drawZone(req.body));
  }),
);

/** PATCH /zones/:id — Moves, widens or renames one drawn here. */
adminRoutes.patch(
  '/zones/:id',
  validate(idParams, 'params'),
  validate(moveZoneBody),
  asyncHandler(async (req, res) => {
    res.json(await moveZone(req.params.id, req.body, isLead(requirePlayer(req))));
  }),
);

/** DELETE /zones/:id — Removes one drawn here that no law names. */
adminRoutes.delete(
  '/zones/:id',
  validate(idParams, 'params'),
  asyncHandler(async (req, res) => {
    await removeZone(req.params.id);
    res.status(204).end();
  }),
);

/** GET /laws/findings — What does not hold together among the laws that stand. */
adminRoutes.get(
  '/laws/findings',
  asyncHandler(async (_req, res) => {
    res.json({ items: await reviewAll() });
  }),
);

/** POST /laws/review — The same for a law being written. Nothing is recorded. */
adminRoutes.post(
  '/laws/review',
  validate(reviewBody),
  asyncHandler(async (req, res) => {
    res.json({ findings: await reviewLaw({ ...req.body, startsAt: req.body.startsAt ?? new Date() }) });
  }),
);

/** GET /laws?authorityId=&lineId= — The laws in their last version, or every version of one. */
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
    res.status(201).json(await createLaw(content, authorOf(req), startsAt));
  }),
);

/** POST /laws/preview — What rules, written or not yet, come to for an example. Nothing is recorded. */
adminRoutes.post('/laws/preview', validate(previewBody), (req, res, next) => {
  try {
    const { measures, repeat, ...rules } = req.body;
    checkRules(rules);
    const sanctions = stepOf(rules.steps, repeat);
    const applies = rules.conditions.every((c: Parameters<typeof meets>[0]) => meets(c, measures));
    res.json({
      applies,
      sanctions: applies ? sanctions : [],
      fine: applies ? fineOf(sanctions, measures, env.law.maxFine) : 0,
      standing: applies ? standingLosses(sanctions, 0) : {},
    });
  } catch (err) {
    next(err);
  }
});

/** GET /laws/:id — A version of a law, and what the law has done. */
adminRoutes.get(
  '/laws/:id',
  validate(idParams, 'params'),
  asyncHandler(async (req, res) => {
    const law = await getLaw(req.params.id);
    res.json({ law, figures: await figuresOf(law.lineId) });
  }),
);

/** PATCH /laws/:id — Amends a law: answers its new version. */
adminRoutes.patch(
  '/laws/:id',
  validate(idParams, 'params'),
  validate(amendLawBody),
  asyncHandler(async (req, res) => {
    res.json(await amendLaw(req.params.id, req.body, authorOf(req)));
  }),
);

/** POST /laws/:id/repeal — Ends a law now. */
adminRoutes.post(
  '/laws/:id/repeal',
  validate(idParams, 'params'),
  asyncHandler(async (req, res) => {
    res.json(await repealLaw(req.params.id, authorOf(req)));
  }),
);

/** GET /offences?playerId=&authorityId=&lineId=&placeId=&status= — The offences, the newest first. */
adminRoutes.get(
  '/offences',
  validate(offencesQuery, 'query'),
  asyncHandler(async (req, res) => {
    res.json(await listOffences(req.query, pageOf(req.query)));
  }),
);

/** POST /offences/:id/pardon — Forgives an offence, and gives back what it took. */
adminRoutes.post(
  '/offences/:id/pardon',
  requireLead,
  validate(idParams, 'params'),
  asyncHandler(async (req, res) => {
    res.json(await pardon(req.params.id, requirePlayer(req).id));
  }),
);

/** GET /permits?authorityId=&code=&holderId= — The permits, the newest first. */
adminRoutes.get(
  '/permits',
  validate(permitsQuery, 'query'),
  asyncHandler(async (req, res) => {
    const { authorityId, code, holderId } = req.query as { authorityId?: string; code?: string; holderId?: string };
    res.json(await listPermits({ authorityId, code, holderIds: holderId ? [holderId] : undefined }, pageOf(req.query)));
  }),
);

/** POST /permits — Gives a permit to a player or a corporation. */
adminRoutes.post(
  '/permits',
  requireLead,
  validate(permitBody),
  asyncHandler(async (req, res) => {
    res.status(201).json(await grantPermit(req.body, requirePlayer(req).id));
  }),
);

/** POST /permits/:id/revoke — Ends a permit now. */
adminRoutes.post(
  '/permits/:id/revoke',
  requireLead,
  validate(idParams, 'params'),
  asyncHandler(async (req, res) => {
    res.json(await revokePermit(req.params.id, requirePlayer(req).id));
  }),
);
