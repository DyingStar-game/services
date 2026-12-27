/**
 * Player API, behind `playerAuth`: the laws of a place, and one's own offences and permits.
 */
import { Router, type IRouter } from 'express';

import { currentLang } from '../i18n/index.js';
import { asyncHandler } from '../lib/asyncHandler.js';
import { pageQuery } from '../lib/pagination.js';
import { requirePlayer } from '../middleware/auth.js';
import { inLanguage } from '../lib/localized.js';
import { validate } from '../middleware/validate.js';
import { lawsOfPlace } from '../services/laws.service.js';
import { listOffences } from '../services/offences.service.js';
import { listPermits } from '../services/permits.service.js';
import { placeQuery } from './schemas.js';

export const lawsRoutes: IRouter = Router();
export const meRoutes: IRouter = Router();

/**
 * GET /laws?placeId= — The laws of a place, in the player's language. Who wrote them is not said, and
 * laws on trial are left out: they cost nothing.
 */
lawsRoutes.get(
  '/',
  validate(placeQuery, 'query'),
  asyncHandler(async (req, res) => {
    const lang = currentLang();
    const found = (await lawsOfPlace(String(req.query.placeId))).filter(({ law }) => law.enforced);
    res.json({
      items: found.map(({ law, power }) => ({
        id: law.id,
        power: { id: power.id, name: power.name, level: power.level },
        act: law.act,
        conditions: law.conditions,
        graceMinutes: law.graceMinutes,
        steps: law.steps,
        permits: law.exemptions.flatMap((e) => (e.type === 'permit' ? [e.code] : [])),
        title: inLanguage(law.title, lang),
        description: inLanguage(law.description, lang),
        startsAt: law.startsAt,
        endsAt: law.endsAt,
      })),
    });
  }),
);

const pageOf = (query: Record<string, unknown>) => ({ limit: Number(query.limit), offset: Number(query.offset) });

/** GET /me/offences — The caller's offences, the newest first. */
meRoutes.get(
  '/offences',
  validate(pageQuery, 'query'),
  asyncHandler(async (req, res) => {
    const found = await listOffences({ playerId: requirePlayer(req).id, enforced: true }, pageOf(req.query));
    const lang = currentLang();
    res.json({
      ...found,
      items: found.items.map((o) => ({
        id: o.id,
        lawId: o.lawId,
        title: inLanguage(o.lawTitle, lang),
        act: o.act,
        placeId: o.placeId,
        place: o.placeName,
        occurredAt: o.occurredAt,
        dueAt: o.dueAt,
        status: o.status,
        repeat: o.repeat,
        fineDue: o.fineDue,
        fineDebited: o.fineDebited,
        standingLost: o.standingLost,
      })),
    });
  }),
);

/** GET /me/permits — The permits the caller holds in person. */
meRoutes.get(
  '/permits',
  validate(pageQuery, 'query'),
  asyncHandler(async (req, res) => {
    const found = await listPermits({ holderIds: [requirePlayer(req).id], current: true }, pageOf(req.query));
    res.json({
      ...found,
      items: found.items.map((p) => ({ id: p.id, authorityId: p.authorityId, code: p.code, startsAt: p.startsAt, endsAt: p.endsAt })),
    });
  }),
);
