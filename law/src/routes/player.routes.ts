/**
 * Player API, behind `playerAuth`: the laws of a place, and one's own offences.
 */
import { Router, type IRouter } from 'express';

import { currentLang } from '../i18n/index.js';
import { asyncHandler } from '../lib/asyncHandler.js';
import { pageQuery } from '../lib/pagination.js';
import { requirePlayer } from '../middleware/auth.js';
import { validate } from '../middleware/validate.js';
import { lawsOfPlace } from '../services/laws.service.js';
import { listOffences } from '../services/offences.service.js';
import { placeQuery } from './schemas.js';

export const lawsRoutes: IRouter = Router();
export const meRoutes: IRouter = Router();

/** GET /laws?placeId= — The laws of a place, in the player's language. Who wrote them is not said. */
lawsRoutes.get(
  '/',
  validate(placeQuery, 'query'),
  asyncHandler(async (req, res) => {
    const lang = currentLang();
    const items = (await lawsOfPlace(String(req.query.placeId))).map((law) => ({
      id: law.id,
      authorityId: law.authorityId,
      placeId: law.placeId,
      kind: law.kind,
      detections: law.detections,
      graceMinutes: law.graceMinutes,
      sanctions: law.sanctions,
      title: law.title[lang],
      description: law.description[lang],
      startsAt: law.startsAt,
      endsAt: law.endsAt,
    }));
    res.json({ items });
  }),
);

/** GET /me/offences — The caller's offences, the newest first. */
meRoutes.get(
  '/offences',
  validate(pageQuery, 'query'),
  asyncHandler(async (req, res) => {
    const found = await listOffences(
      { playerId: requirePlayer(req).id },
      { limit: Number(req.query.limit), offset: Number(req.query.offset) },
    );
    const lang = currentLang();
    res.json({
      ...found,
      items: found.items.map((o) => ({
        id: o.id,
        lawId: o.lawId,
        title: o.lawTitle[lang],
        kind: o.kind,
        placeId: o.placeId,
        occurredAt: o.occurredAt,
        dueAt: o.dueAt,
        status: o.status,
        fineDebited: o.fineDebited,
        standingLost: o.standingLost,
      })),
    });
  }),
);
