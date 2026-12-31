/**
 * Corporation routes (`/api/corporations`, authenticated player).
 */
import { Router, type IRouter } from 'express';

import { asyncHandler } from '../lib/asyncHandler.js';
import { requirePlayer } from '../middleware/auth.js';
import { validate } from '../middleware/validate.js';
import { listCorporationActivity } from '../services/corporationActivity.service.js';
import * as radio from '../services/corporationRadio.service.js';
import * as ranks from '../services/corporationRanks.service.js';
import * as requests from '../services/corporationRequests.service.js';
import * as corporations from '../services/corporations.service.js';
import {
  corporationIdParams,
  corporationMemberParams,
  corporationParentBody,
  corporationPatchBody,
  corporationPoliticalBody,
  corporationRankParams,
  corporationRequestParams,
  createCorporationBody,
  joinCorporationBody,
  limitQuery,
  memberRankBody,
  radioChannelBody,
  radioChannelParams,
  radioChannelPatchBody,
  rankBody,
  rankPatchBody,
  searchQuery,
  targetPlayerBody,
} from './schemas.js';

/** Router for corporations, their members, ranks and join requests. */
export const corporationsRoutes: IRouter = Router();

/** GET /?search=&limit=&offset= — Public directory (`{ items, total, limit, offset }`). */
corporationsRoutes.get(
  '/',
  validate(searchQuery, 'query'),
  asyncHandler(async (req, res) => {
    res.json(await corporations.listCorporations(String(req.query.search ?? ''), Number(req.query.limit), Number(req.query.offset)));
  }),
);

/** POST / — Create a corporation; the caller becomes CEO. */
corporationsRoutes.post(
  '/',
  validate(createCorporationBody),
  asyncHandler(async (req, res) => {
    res.status(201).json(await corporations.createCorporation(requirePlayer(req).id, req.body));
  }),
);

/** GET /:corporationId — Public corporation page (ranks, members, presence). */
corporationsRoutes.get(
  '/:corporationId',
  validate(corporationIdParams, 'params'),
  asyncHandler(async (req, res) => {
    res.json(await corporations.getCorporationPage(req.params.corporationId));
  }),
);

/** PATCH /:corporationId — Edit corporation (manage_corporation). */
corporationsRoutes.patch(
  '/:corporationId',
  validate(corporationIdParams, 'params'),
  validate(corporationPatchBody),
  asyncHandler(async (req, res) => {
    res.json(await corporations.updateCorporation(req.params.corporationId, requirePlayer(req).id, req.body));
  }),
);

/** DELETE /:corporationId — Disband (CEO). */
corporationsRoutes.delete(
  '/:corporationId',
  validate(corporationIdParams, 'params'),
  asyncHandler(async (req, res) => {
    await corporations.disbandCorporation(req.params.corporationId, requirePlayer(req).id);
    res.status(204).send();
  }),
);

/** GET /:corporationId/subsidiaries — Direct subsidiaries (public, paginated). */
corporationsRoutes.get(
  '/:corporationId/subsidiaries',
  validate(corporationIdParams, 'params'),
  validate(limitQuery, 'query'),
  asyncHandler(async (req, res) => {
    await corporations.requireCorporation(req.params.corporationId);
    res.json(await corporations.listSubsidiaries(req.params.corporationId, Number(req.query.limit), Number(req.query.offset)));
  }),
);

/** PUT /:corporationId/parent — Attach to a holding company, or detach (manage_corporation). */
corporationsRoutes.put(
  '/:corporationId/parent',
  validate(corporationIdParams, 'params'),
  validate(corporationParentBody),
  asyncHandler(async (req, res) => {
    res.json(
      await corporations.setCorporationParent(
        req.params.corporationId,
        requirePlayer(req).id,
        req.body.parentId ?? null,
      ),
    );
  }),
);

/** PUT /:corporationId/politics — Attach to a political entity (fiscal home), or detach (manage_corporation). */
corporationsRoutes.put(
  '/:corporationId/politics',
  validate(corporationIdParams, 'params'),
  validate(corporationPoliticalBody),
  asyncHandler(async (req, res) => {
    res.json(
      await corporations.setCorporationPoliticalEntity(
        req.params.corporationId,
        requirePlayer(req).id,
        req.body.politicalEntityId ?? null,
      ),
    );
  }),
);

/** POST /:corporationId/transfer — Transfer leadership (CEO). */
corporationsRoutes.post(
  '/:corporationId/transfer',
  validate(corporationIdParams, 'params'),
  validate(targetPlayerBody),
  asyncHandler(async (req, res) => {
    res.json(await corporations.transferCorporationCeo(req.params.corporationId, requirePlayer(req).id, req.body.playerId));
  }),
);

/** GET /:corporationId/activity — Internal journal (members only). */
corporationsRoutes.get(
  '/:corporationId/activity',
  validate(corporationIdParams, 'params'),
  validate(limitQuery, 'query'),
  asyncHandler(async (req, res) => {
    await corporations.requireCorporationMember(req.params.corporationId, requirePlayer(req).id);
    res.json(await listCorporationActivity(req.params.corporationId, Number(req.query.limit), Number(req.query.offset)));
  }),
);

// ── Members ─────────────────────────────────────────────────────────────────

/** GET /:corporationId/members — Members with rank and presence (paginated). */
corporationsRoutes.get(
  '/:corporationId/members',
  validate(corporationIdParams, 'params'),
  validate(limitQuery, 'query'),
  asyncHandler(async (req, res) => {
    await corporations.requireCorporation(req.params.corporationId);
    res.json(await corporations.listCorporationMembers(req.params.corporationId, Number(req.query.limit), Number(req.query.offset)));
  }),
);

/** PATCH /:corporationId/members/:playerId — Change a member's rank (manage_members). */
corporationsRoutes.patch(
  '/:corporationId/members/:playerId',
  validate(corporationMemberParams, 'params'),
  validate(memberRankBody),
  asyncHandler(async (req, res) => {
    res.json(
      await corporations.setCorporationMemberRank(
        req.params.corporationId,
        requirePlayer(req).id,
        req.params.playerId,
        req.body.rankId,
      ),
    );
  }),
);

/** DELETE /:corporationId/members/:playerId — Leave (self) or kick (manage_members). */
corporationsRoutes.delete(
  '/:corporationId/members/:playerId',
  validate(corporationMemberParams, 'params'),
  asyncHandler(async (req, res) => {
    await corporations.removeCorporationMember(req.params.corporationId, requirePlayer(req).id, req.params.playerId);
    res.status(204).send();
  }),
);

// ── Ranks ───────────────────────────────────────────────────────────────────

/** GET /:corporationId/radio-channels — Channels the corporation made (its members), and whether the caller may change them. */
corporationsRoutes.get(
  '/:corporationId/radio-channels',
  validate(corporationIdParams, 'params'),
  asyncHandler(async (req, res) => {
    res.json(await radio.listRadioChannels(req.params.corporationId, requirePlayer(req).id));
  }),
);

/** POST /:corporationId/radio-channels — Create a channel (manage_radio). */
corporationsRoutes.post(
  '/:corporationId/radio-channels',
  validate(corporationIdParams, 'params'),
  validate(radioChannelBody),
  asyncHandler(async (req, res) => {
    res.status(201).json(await radio.createRadioChannel(req.params.corporationId, requirePlayer(req).id, req.body));
  }),
);

/** PATCH /:corporationId/radio-channels/:channelId — Rename it, change its ranks (manage_radio). */
corporationsRoutes.patch(
  '/:corporationId/radio-channels/:channelId',
  validate(radioChannelParams, 'params'),
  validate(radioChannelPatchBody),
  asyncHandler(async (req, res) => {
    res.json(
      await radio.updateRadioChannel(req.params.corporationId, requirePlayer(req).id, req.params.channelId, req.body),
    );
  }),
);

/** DELETE /:corporationId/radio-channels/:channelId — Delete it (manage_radio). */
corporationsRoutes.delete(
  '/:corporationId/radio-channels/:channelId',
  validate(radioChannelParams, 'params'),
  asyncHandler(async (req, res) => {
    await radio.deleteRadioChannel(req.params.corporationId, requirePlayer(req).id, req.params.channelId);
    res.status(204).send();
  }),
);

/** GET /:corporationId/ranks — Ranks, highest first. */
corporationsRoutes.get(
  '/:corporationId/ranks',
  validate(corporationIdParams, 'params'),
  asyncHandler(async (req, res) => {
    await corporations.requireCorporation(req.params.corporationId);
    res.json(await corporations.listCorporationRanks(req.params.corporationId));
  }),
);

/** POST /:corporationId/ranks — Create a rank (manage_ranks). */
corporationsRoutes.post(
  '/:corporationId/ranks',
  validate(corporationIdParams, 'params'),
  validate(rankBody),
  asyncHandler(async (req, res) => {
    res.status(201).json(await ranks.createCorporationRank(req.params.corporationId, requirePlayer(req).id, req.body));
  }),
);

/** PATCH /:corporationId/ranks/:rankId — Edit a rank (manage_ranks). */
corporationsRoutes.patch(
  '/:corporationId/ranks/:rankId',
  validate(corporationRankParams, 'params'),
  validate(rankPatchBody),
  asyncHandler(async (req, res) => {
    res.json(
      await ranks.updateCorporationRank(
        req.params.corporationId,
        requirePlayer(req).id,
        Number(req.params.rankId),
        req.body,
      ),
    );
  }),
);

/** DELETE /:corporationId/ranks/:rankId — Delete a rank (manage_ranks). */
corporationsRoutes.delete(
  '/:corporationId/ranks/:rankId',
  validate(corporationRankParams, 'params'),
  asyncHandler(async (req, res) => {
    await ranks.deleteCorporationRank(req.params.corporationId, requirePlayer(req).id, Number(req.params.rankId));
    res.status(204).send();
  }),
);

// ── Recruitment ─────────────────────────────────────────────────────────────

/** POST /:corporationId/join — Join directly (open) or apply (apply). */
corporationsRoutes.post(
  '/:corporationId/join',
  validate(corporationIdParams, 'params'),
  validate(joinCorporationBody),
  asyncHandler(async (req, res) => {
    const result = await requests.requestJoinCorporation(req.params.corporationId, requirePlayer(req).id, req.body.message);
    res.status(result.joined ? 200 : 201).json(result);
  }),
);

/** POST /:corporationId/invitations — Invite a player (invite). */
corporationsRoutes.post(
  '/:corporationId/invitations',
  validate(corporationIdParams, 'params'),
  validate(targetPlayerBody),
  asyncHandler(async (req, res) => {
    const result = await requests.inviteCorporationPlayer(req.params.corporationId, requirePlayer(req).id, req.body.playerId);
    res.status(result.joined ? 200 : 201).json(result);
  }),
);

/** GET /:corporationId/requests — Pending applications and invitations (recruit or invite, paginated). */
corporationsRoutes.get(
  '/:corporationId/requests',
  validate(corporationIdParams, 'params'),
  validate(limitQuery, 'query'),
  asyncHandler(async (req, res) => {
    res.json(await requests.listCorporationRequests(req.params.corporationId, requirePlayer(req).id, Number(req.query.limit), Number(req.query.offset)));
  }),
);

/** POST /:corporationId/requests/:id/accept — Accept an application (recruit). */
corporationsRoutes.post(
  '/:corporationId/requests/:id/accept',
  validate(corporationRequestParams, 'params'),
  asyncHandler(async (req, res) => {
    await requests.resolveCorporationRequest(req.params.corporationId, requirePlayer(req).id, Number(req.params.id), true);
    res.status(204).send();
  }),
);

/** POST /:corporationId/requests/:id/decline — Decline an application (recruit) or withdraw an invitation (invite). */
corporationsRoutes.post(
  '/:corporationId/requests/:id/decline',
  validate(corporationRequestParams, 'params'),
  asyncHandler(async (req, res) => {
    await requests.resolveCorporationRequest(req.params.corporationId, requirePlayer(req).id, Number(req.params.id), false);
    res.status(204).send();
  }),
);