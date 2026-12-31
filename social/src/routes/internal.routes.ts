/**
 * Internal routes for the game server and trusted services (`/api/internal`). The caller is
 * authenticated by `serviceAuth` (Keycloak service account) on the mount point, then each
 * route requires its capability role.
 */
import { Router, type IRouter } from 'express';

import type { PoliticalEntityType } from '../db/schema/index.js';
import { asyncHandler } from '../lib/asyncHandler.js';
import { HttpError } from '../lib/httpError.js';
import { requireServiceRole, SERVICE_ROLES } from '../middleware/auth.js';
import { validate } from '../middleware/validate.js';
import { recordActivity } from '../services/activity.service.js';
import { authorize, authorizeAll, corporationRoster, permissionCatalog } from '../services/authorize.service.js';
import { recordEncounter } from '../services/encounters.service.js';
import {
  addNpcCorporationMember,
  createCorporation,
  disbandCorporation,
  getCorporationMembership,
  listCorporationMemberships,
  removeCorporationMember,
  removeNpcCorporationMember,
  requireCorporation,
  setCorporationMemberRank,
  transferCorporationCeoInternally,
  updateCorporation,
  appointNpcCeo,
  ensureWorldCorporation,
  requireLedCorporation,
  revokeNpcCeo,
} from '../services/corporations.service.js';
import { findRelation } from '../services/friends.service.js';
import { getGroupMembership, getGroupSummary, getPlayerGroup } from '../services/groups.service.js';
import {
  addNpcPoliticalMember,
  adoptOffices,
  createPoliticalEntity,
  headTitle,
  disbandPoliticalEntity,
  findPoliticalEntities,
  getPoliticalMembership,
  listPoliticalAncestors,
  listPoliticalChildren,
  listPoliticalMemberships,
  removeNpcPoliticalMember,
  requirePoliticalEntity,
  setPoliticalEntityParentAsSystem,
  transferPoliticalHead,
  appointNpcPoliticalHead,
  revokeNpcPoliticalHead,
  updatePoliticalEntity,
  setNpcOnly,
} from '../services/politics.service.js';
import { getPresence, listOnline, setPresence, setPresenceBatch } from '../services/presence.service.js';
import { addStanding, getStanding } from '../services/standing.service.js';
import { announce, audienceOf } from '../services/announcements.service.js';
import { notifyPlayer } from '../services/notifications.service.js';
import {
  applyStats,
  ensureNpcProfile,
  ensureProfile,
  getProfile,
  getProfilesByIds,
  searchProfiles,
} from '../services/profiles.service.js';
import { withLivePlaytime } from '../services/playtime.service.js';
import { adjustReputation, rehabilitate } from '../services/reputation.service.js';
import { listActiveSanctions } from '../services/sanctions.service.js';
import {
  activityBody,
  announcementBody,
  announcementPreviewBody,
  authorizeBody,
  corporationIdParams,
  corporationMemberParams,
  rosterQuery,
  corporationPatchBody,
  corporationQueryOptional,
  corporationQueryRequired,
  encounterBody,
  friendshipParams,
  groupIdParams,
  groupQueryOptional,
  corporationTickerParams,
  internalCreateCorporationBody,
  internalWorldCorporationBody,
  internalCreatePoliticalEntityBody,
  internalPoliticsListQuery,
  internalProfileQuery,
  limitQuery,
  memberRankBody,
  npcCorporationBody,
  npcOnlyBody,
  npcPoliticalBody,
  npcProfileBody,
  notificationBody,
  playerIdParams,
  politicalEntityIdParams,
  politicalOfficesBody,
  politicalEntityPatchBody,
  politicalParentBody,
  politicalQueryOptional,
  politicalQueryRequired,
  presenceBatchBody,
  presenceBody,
  statsBody,
  standingBody,
  targetPlayerBody,
  appointHeadBody,
  revokeHeadBody,
  upsertPlayerBody,
} from './schemas.js';

/** Router for game-server driven updates. */
export const internalRoutes: IRouter = Router();

/** PUT /players/:playerId — Ensure a profile exists at login (existing display name is kept). */
internalRoutes.put(
  '/players/:playerId',
  requireServiceRole(SERVICE_ROLES.profileWrite),
  validate(playerIdParams, 'params'),
  validate(upsertPlayerBody),
  asyncHandler(async (req, res) => {
    res.json(await ensureProfile(req.params.playerId, req.body.displayName));
  }),
);

/** GET /players/online — Everybody in game now, with their status; who is missing is offline (before `/players/:playerId`). */
internalRoutes.get(
  '/players/online',
  requireServiceRole(SERVICE_ROLES.profileRead),
  asyncHandler(async (_req, res) => {
    const players = await listOnline();
    res.json({ players: players.map(({ playerId, status }) => ({ playerId, status })) });
  }),
);

/** GET /players/:playerId — Full profile (incl. reputation), or null when it does not exist. */
internalRoutes.get(
  '/players/:playerId',
  requireServiceRole(SERVICE_ROLES.profileRead),
  validate(playerIdParams, 'params'),
  asyncHandler(async (req, res) => {
    const profile = await getProfile(req.params.playerId);
    res.json(profile ? await withLivePlaytime(profile) : null);
  }),
);

/** GET /players/:playerId/standing — Character standing per domain (empty map when none). */
internalRoutes.get(
  '/players/:playerId/standing',
  requireServiceRole(SERVICE_ROLES.profileRead),
  validate(playerIdParams, 'params'),
  asyncHandler(async (req, res) => {
    res.json({ playerId: req.params.playerId, standing: await getStanding(req.params.playerId) });
  }),
);

/** PATCH /players/:playerId/standing — Apply a signed standing delta on one domain. */
internalRoutes.patch(
  '/players/:playerId/standing',
  requireServiceRole(SERVICE_ROLES.standingWrite),
  validate(playerIdParams, 'params'),
  validate(standingBody),
  asyncHandler(async (req, res) => {
    const standing = await addStanding(req.params.playerId, req.body.domain, req.body.amount);
    res.json({ playerId: req.params.playerId, domain: req.body.domain, standing });
  }),
);

/** PUT /players/:playerId/presence — Set status and location. */
internalRoutes.put(
  '/players/:playerId/presence',
  requireServiceRole(SERVICE_ROLES.profileWrite),
  validate(playerIdParams, 'params'),
  validate(presenceBody),
  asyncHandler(async (req, res) => {
    res.json(await setPresence(req.params.playerId, req.body.status, req.body.location));
  }),
);

/** GET /players/:playerId/presence — Status and location of a player (default offline, location null). */
internalRoutes.get(
  '/players/:playerId/presence',
  requireServiceRole(SERVICE_ROLES.profileRead),
  validate(playerIdParams, 'params'),
  asyncHandler(async (req, res) => {
    res.json({ playerId: req.params.playerId, ...(await getPresence(req.params.playerId)) });
  }),
);

/**
 * GET /players/:playerId/friendship/:otherPlayerId — Whether the pair has an accepted
 * friendship (either direction). Used by the chat auth service for DM topic ACLs.
 */
internalRoutes.get(
  '/players/:playerId/friendship/:otherPlayerId',
  requireServiceRole(SERVICE_ROLES.profileRead),
  validate(friendshipParams, 'params'),
  asyncHandler(async (req, res) => {
    const relation = await findRelation(req.params.playerId, req.params.otherPlayerId);
    res.json({ friends: relation?.status === 'accepted' });
  }),
);

/**
 * PUT /players/presence/batch — Batch heartbeat: refresh the TTL of every active player
 * of a game server (one call per minute instead of one per player). Players absent from
 * the call expire back to `offline` on TTL. Omitted `status` keeps a live one.
 */
internalRoutes.put(
  '/players/presence/batch',
  requireServiceRole(SERVICE_ROLES.profileWrite),
  validate(presenceBatchBody),
  asyncHandler(async (req, res) => {
    res.json(await setPresenceBatch(req.body.players));
  }),
);

/** PUT /players/:playerId/npc — Create or update a server-managed NPC profile. */
internalRoutes.put(
  '/players/:playerId/npc',
  requireServiceRole(SERVICE_ROLES.profileWrite),
  validate(playerIdParams, 'params'),
  validate(npcProfileBody),
  asyncHandler(async (req, res) => {
    res.json(await ensureNpcProfile(req.params.playerId, req.body));
  }),
);

/** PUT /players/:playerId/corporation — Add an NPC to a corporation (rank optional, default when omitted). */
internalRoutes.put(
  '/players/:playerId/corporation',
  requireServiceRole(SERVICE_ROLES.corporationWrite),
  validate(playerIdParams, 'params'),
  validate(npcCorporationBody),
  asyncHandler(async (req, res) => {
    const member = await addNpcCorporationMember(req.body.corporationId, req.params.playerId, req.body.rankId);
    res.json({
      corporationId: member.corporationId,
      playerId: member.playerId,
      rankId: member.rankId,
      joinedAt: member.joinedAt,
    });
  }),
);

/** DELETE /players/:playerId/corporation?corporationId= — Remove an NPC from one corporation. */
internalRoutes.delete(
  '/players/:playerId/corporation',
  requireServiceRole(SERVICE_ROLES.corporationWrite),
  validate(playerIdParams, 'params'),
  validate(corporationQueryRequired, 'query'),
  asyncHandler(async (req, res) => {
    await removeNpcCorporationMember(req.query.corporationId as string, req.params.playerId);
    res.status(204).send();
  }),
);

/**
 * POST /corporations — Create a corporation with an explicit CEO (player or NPC).
 * Lets the game server seed fully-NPC corporations.
 */
internalRoutes.post(
  '/corporations',
  requireServiceRole(SERVICE_ROLES.corporationWrite),
  validate(internalCreateCorporationBody),
  asyncHandler(async (req, res) => {
    const { ceoId, ...data } = req.body;
    res.status(201).json(await createCorporation(ceoId, data));
  }),
);

/**
 * PUT /corporations/by-ticker/:ticker — A company of the world: the one that has this ticker, untouched, else a new one
 * with no CEO (closed to recruitment). Idempotent, for the world's import.
 */
internalRoutes.put(
  '/corporations/by-ticker/:ticker',
  requireServiceRole(SERVICE_ROLES.corporationWrite),
  validate(corporationTickerParams, 'params'),
  validate(internalWorldCorporationBody),
  asyncHandler(async (req, res) => {
    const { corporation, created } = await ensureWorldCorporation(req.params.ticker, req.body);
    res.status(created ? 201 : 200).json(corporation);
  }),
);

/** POST /corporations/:corporationId/appoint-ceo — An NPC takes a vacant (or NPC-held) head; never a player's. */
internalRoutes.post(
  '/corporations/:corporationId/appoint-ceo',
  requireServiceRole(SERVICE_ROLES.corporationWrite),
  validate(corporationIdParams, 'params'),
  validate(targetPlayerBody),
  asyncHandler(async (req, res) => {
    res.json(await appointNpcCeo(req.params.corporationId, req.body.playerId));
  }),
);

/** POST /corporations/:corporationId/revoke-ceo — The NPC leaves the head vacant; 409 when it is not the CEO any more. */
internalRoutes.post(
  '/corporations/:corporationId/revoke-ceo',
  requireServiceRole(SERVICE_ROLES.corporationWrite),
  validate(corporationIdParams, 'params'),
  validate(targetPlayerBody),
  asyncHandler(async (req, res) => {
    res.json(await revokeNpcCeo(req.params.corporationId, req.body.playerId));
  }),
);

/** PATCH /corporations/:corporationId — Edit a corporation, acting as its current CEO. */
internalRoutes.patch(
  '/corporations/:corporationId',
  requireServiceRole(SERVICE_ROLES.corporationWrite),
  validate(corporationIdParams, 'params'),
  validate(corporationPatchBody),
  asyncHandler(async (req, res) => {
    const { ceoId } = await requireLedCorporation(req.params.corporationId);
    res.json(await updateCorporation(req.params.corporationId, ceoId, req.body));
  }),
);

/** DELETE /corporations/:corporationId — Disband a corporation, acting as its current CEO. */
internalRoutes.delete(
  '/corporations/:corporationId',
  requireServiceRole(SERVICE_ROLES.corporationWrite),
  validate(corporationIdParams, 'params'),
  asyncHandler(async (req, res) => {
    const { ceoId } = await requireLedCorporation(req.params.corporationId);
    await disbandCorporation(req.params.corporationId, ceoId);
    res.status(204).send();
  }),
);

/** POST /corporations/:corporationId/transfer — Transfer the CEO, acting as the current CEO; a players' corporation never to an NPC. */
internalRoutes.post(
  '/corporations/:corporationId/transfer',
  requireServiceRole(SERVICE_ROLES.corporationWrite),
  validate(corporationIdParams, 'params'),
  validate(targetPlayerBody),
  asyncHandler(async (req, res) => {
    res.json(await transferCorporationCeoInternally(req.params.corporationId, req.body.playerId));
  }),
);

/** PATCH /corporations/:corporationId/members/:playerId — Assign a member's rank, acting as the CEO. */
internalRoutes.patch(
  '/corporations/:corporationId/members/:playerId',
  requireServiceRole(SERVICE_ROLES.corporationWrite),
  validate(corporationMemberParams, 'params'),
  validate(memberRankBody),
  asyncHandler(async (req, res) => {
    const { ceoId } = await requireLedCorporation(req.params.corporationId);
    res.json(
      await setCorporationMemberRank(
        req.params.corporationId,
        ceoId,
        req.params.playerId,
        req.body.rankId,
      ),
    );
  }),
);

/** DELETE /corporations/:corporationId/members/:playerId — Remove a member, acting as the CEO. */
internalRoutes.delete(
  '/corporations/:corporationId/members/:playerId',
  requireServiceRole(SERVICE_ROLES.corporationWrite),
  validate(corporationMemberParams, 'params'),
  asyncHandler(async (req, res) => {
    const { ceoId } = await requireLedCorporation(req.params.corporationId);
    await removeCorporationMember(req.params.corporationId, ceoId, req.params.playerId);
    res.status(204).send();
  }),
);

/**
 * GET /corporations/:corporationId/roster?action= — Every member with their rank and whether it holds
 * `action` (economie's payroll: who is the leader, who the treasurer). 404 for an unknown corporation.
 */
internalRoutes.get(
  '/corporations/:corporationId/roster',
  requireServiceRole(SERVICE_ROLES.corporationRead),
  validate(corporationIdParams, 'params'),
  validate(rosterQuery, 'query'),
  asyncHandler(async (req, res) => {
    const corporation = await requireCorporation(req.params.corporationId);
    res.json({ items: await corporationRoster(corporation.id, String(req.query.action)) });
  }),
);

/** GET /corporations/:corporationId/politics — Corporation's political (fiscal) attachment. */
internalRoutes.get(
  '/corporations/:corporationId/politics',
  requireServiceRole(SERVICE_ROLES.corporationRead),
  validate(corporationIdParams, 'params'),
  asyncHandler(async (req, res) => {
    const corporation = await requireCorporation(req.params.corporationId);
    res.json({ corporationId: corporation.id, politicalEntityId: corporation.politicalEntityId });
  }),
);

// ── Politics (game server) ──────────────────────────────────────────────────

/**
 * POST /politics — Create a political entity with an explicit head (player or NPC), or without
 * one (`headId` omitted/null: system-governed, head office vacant).
 */
internalRoutes.post(
  '/politics',
  requireServiceRole(SERVICE_ROLES.politicsWrite),
  validate(internalCreatePoliticalEntityBody),
  asyncHandler(async (req, res) => {
    const { headId, ...data } = req.body;
    res.status(201).json(await createPoliticalEntity(headId ?? null, data));
  }),
);

/** PUT /politics/:entityId/npc-only — Keep the offices and companies of a whole power for NPCs, or open them to players. */
internalRoutes.put(
  '/politics/:entityId/npc-only',
  requireServiceRole(SERVICE_ROLES.politicsWrite),
  validate(politicalEntityIdParams, 'params'),
  validate(npcOnlyBody),
  asyncHandler(async (req, res) => {
    res.json(await setNpcOnly(req.params.entityId, req.body.npcOnly));
  }),
);

/** PUT /politics/:entityId/offices — Titles of its own for an entity whose offices nobody has changed: `{ adopted }`. */
internalRoutes.put(
  '/politics/:entityId/offices',
  requireServiceRole(SERVICE_ROLES.politicsWrite),
  validate(politicalEntityIdParams, 'params'),
  validate(politicalOfficesBody),
  asyncHandler(async (req, res) => {
    res.json({ adopted: await adoptOffices(req.params.entityId, req.body.offices) });
  }),
);

/**
 * GET /politics?type=&parentId=&name=&limit=&offset= — Exact-match lookup (`name` is exact,
 * for idempotent bootstrap), `{ items, total, limit, offset }` ordered by name.
 */
internalRoutes.get(
  '/politics',
  requireServiceRole(SERVICE_ROLES.politicsRead),
  validate(internalPoliticsListQuery, 'query'),
  asyncHandler(async (req, res) => {
    res.json(
      await findPoliticalEntities(
        {
          type: req.query.type as PoliticalEntityType | undefined,
          parentId: req.query.parentId as string | undefined,
          name: req.query.name as string | undefined,
        },
        Number(req.query.limit),
        Number(req.query.offset),
      ),
    );
  }),
);

/** GET /politics/:entityId — Political entity (no members/offices), 404 when it does not exist. */
internalRoutes.get(
  '/politics/:entityId',
  requireServiceRole(SERVICE_ROLES.politicsRead),
  validate(politicalEntityIdParams, 'params'),
  asyncHandler(async (req, res) => {
    const entity = await requirePoliticalEntity(req.params.entityId);
    res.json({ ...entity, headTitle: await headTitle(entity.id) });
  }),
);

/** GET /politics/:entityId/children — Direct lower-level entities (paginated, with member counts). */
internalRoutes.get(
  '/politics/:entityId/children',
  requireServiceRole(SERVICE_ROLES.politicsRead),
  validate(politicalEntityIdParams, 'params'),
  validate(limitQuery, 'query'),
  asyncHandler(async (req, res) => {
    await requirePoliticalEntity(req.params.entityId);
    res.json(await listPoliticalChildren(req.params.entityId, Number(req.query.limit), Number(req.query.offset)));
  }),
);

/** GET /politics/:entityId/ancestors — Ancestors from the direct parent up to the root (nearest first). */
internalRoutes.get(
  '/politics/:entityId/ancestors',
  requireServiceRole(SERVICE_ROLES.politicsRead),
  validate(politicalEntityIdParams, 'params'),
  asyncHandler(async (req, res) => {
    res.json(await listPoliticalAncestors(req.params.entityId));
  }),
);

/**
 * PUT /politics/:entityId/parent — Attach to a higher-level entity, or detach (`null`). Same
 * level/cycle rules as the player route, without any member permission (system actor).
 */
internalRoutes.put(
  '/politics/:entityId/parent',
  requireServiceRole(SERVICE_ROLES.politicsWrite),
  validate(politicalEntityIdParams, 'params'),
  validate(politicalParentBody),
  asyncHandler(async (req, res) => {
    res.json(await setPoliticalEntityParentAsSystem(req.params.entityId, req.body.parentId ?? null));
  }),
);

/** PATCH /politics/:entityId — Edit a political entity, acting as its current head. */
internalRoutes.patch(
  '/politics/:entityId',
  requireServiceRole(SERVICE_ROLES.politicsWrite),
  validate(politicalEntityIdParams, 'params'),
  validate(politicalEntityPatchBody),
  asyncHandler(async (req, res) => {
    const entity = await requirePoliticalEntity(req.params.entityId);
    if (!entity.headId) throw new HttpError(409, 'NO_HEAD', 'Political entity has no head');
    res.json(await updatePoliticalEntity(req.params.entityId, entity.headId, req.body));
  }),
);

/** DELETE /politics/:entityId — Disband a political entity, acting as its current head. */
internalRoutes.delete(
  '/politics/:entityId',
  requireServiceRole(SERVICE_ROLES.politicsWrite),
  validate(politicalEntityIdParams, 'params'),
  asyncHandler(async (req, res) => {
    const entity = await requirePoliticalEntity(req.params.entityId);
    if (!entity.headId) throw new HttpError(409, 'NO_HEAD', 'Political entity has no head');
    await disbandPoliticalEntity(req.params.entityId, entity.headId);
    res.status(204).send();
  }),
);

/** POST /politics/:entityId/transfer — Transfer the head office, acting as the current head. */
internalRoutes.post(
  '/politics/:entityId/transfer',
  requireServiceRole(SERVICE_ROLES.politicsWrite),
  validate(politicalEntityIdParams, 'params'),
  validate(targetPlayerBody),
  asyncHandler(async (req, res) => {
    const entity = await requirePoliticalEntity(req.params.entityId);
    if (!entity.headId) throw new HttpError(409, 'NO_HEAD', 'Political entity has no head');
    res.json(await transferPoliticalHead(req.params.entityId, entity.headId, req.body.playerId));
  }),
);

/** POST /politics/:entityId/appoint-head — Give a vacant head office to an NPC member. */
internalRoutes.post(
  '/politics/:entityId/appoint-head',
  requireServiceRole(SERVICE_ROLES.politicsWrite),
  validate(politicalEntityIdParams, 'params'),
  validate(appointHeadBody),
  asyncHandler(async (req, res) => {
    res.json(await appointNpcPoliticalHead(req.params.entityId, req.body.playerId, req.body.appointedBy, req.body.replaceNpc));
  }),
);

/** POST /politics/:entityId/revoke-head — Take the head office away from an NPC head (never a player). */
internalRoutes.post(
  '/politics/:entityId/revoke-head',
  requireServiceRole(SERVICE_ROLES.politicsWrite),
  validate(politicalEntityIdParams, 'params'),
  validate(revokeHeadBody),
  asyncHandler(async (req, res) => {
    res.json(await revokeNpcPoliticalHead(req.params.entityId, req.body.playerId, req.body.revokedBy));
  }),
);

/** PUT /players/:playerId/politics — Add an NPC to a political entity (office optional). */
internalRoutes.put(
  '/players/:playerId/politics',
  requireServiceRole(SERVICE_ROLES.politicsWrite),
  validate(playerIdParams, 'params'),
  validate(npcPoliticalBody),
  asyncHandler(async (req, res) => {
    const member = await addNpcPoliticalMember(
      req.body.entityId,
      req.params.playerId,
      req.body.officeId ?? req.body.office,
    );
    res.json({
      entityId: member.entityId,
      playerId: member.playerId,
      officeId: member.officeId,
      joinedAt: member.joinedAt,
    });
  }),
);

/** DELETE /players/:playerId/politics?entityId= — Remove an NPC from a political entity. */
internalRoutes.delete(
  '/players/:playerId/politics',
  requireServiceRole(SERVICE_ROLES.politicsWrite),
  validate(playerIdParams, 'params'),
  validate(politicalQueryRequired, 'query'),
  asyncHandler(async (req, res) => {
    await removeNpcPoliticalMember(req.query.entityId as string, req.params.playerId);
    res.status(204).send();
  }),
);

/**
 * GET /players/:playerId/politics[?entityId=] — Political membership(s) and office of a profile.
 * With `entityId`, returns that membership or null; without, the list of memberships.
 */
internalRoutes.get(
  '/players/:playerId/politics',
  requireServiceRole(SERVICE_ROLES.politicsRead),
  validate(playerIdParams, 'params'),
  validate(politicalQueryOptional, 'query'),
  asyncHandler(async (req, res) => {
    const entityId = req.query.entityId as string | undefined;
    if (entityId) {
      const membership = await getPoliticalMembership(entityId, req.params.playerId);
      res.json(membership ? { ...membership.entity, office: membership.office } : null);
      return;
    }
    const memberships = await listPoliticalMemberships(req.params.playerId, Number(req.query.limit), Number(req.query.offset));
    res.json({
      ...memberships,
      items: memberships.items.map((m) => ({ ...m.entity, office: m.office })),
    });
  }),
);

/** POST /players/:playerId/stats — Apply playtime/reputation deltas and role. */
internalRoutes.post(
  '/players/:playerId/stats',
  requireServiceRole(SERVICE_ROLES.playerWrite),
  validate(playerIdParams, 'params'),
  validate(statsBody),
  asyncHandler(async (req, res) => {
    const { reputationDelta, reputationReason, ...stats } = req.body;
    const profile = Object.keys(stats).length ? await applyStats(req.params.playerId, stats) : await getProfile(req.params.playerId);
    if (reputationDelta) {
      const reputation = await adjustReputation(req.params.playerId, reputationDelta, 'game', reputationReason ?? 'Game event');
      res.json({ ...profile, reputation });
      return;
    }
    res.json(profile);
  }),
);

/** POST /players/:playerId/activity — Append a game activity entry. */
internalRoutes.post(
  '/players/:playerId/activity',
  requireServiceRole(SERVICE_ROLES.playerWrite),
  validate(playerIdParams, 'params'),
  validate(activityBody),
  asyncHandler(async (req, res) => {
    await recordActivity(req.params.playerId, req.body.type, req.body.details);
    res.status(204).send();
  }),
);

/**
 * POST /players/:playerId/notifications — Ephemeral push to the player's MQTT channel
 * (`notify/{playerId}`): only when the player is online, best-effort, nothing stored.
 * Returns `{ delivered, reason? }` — an offline player is not an error.
 */
internalRoutes.post(
  '/players/:playerId/notifications',
  requireServiceRole(SERVICE_ROLES.notifyWrite),
  validate(playerIdParams, 'params'),
  validate(notificationBody),
  asyncHandler(async (req, res) => {
    res.json(await notifyPlayer(req.params.playerId, req.body));
  }),
);

/**
 * POST /announcements — One ephemeral notification for everybody in game, or for those in `area`.
 * Returns `{ audience, delivered }`; nobody there is not an error.
 */
internalRoutes.post(
  '/announcements',
  requireServiceRole(SERVICE_ROLES.notifyWrite),
  validate(announcementBody),
  asyncHandler(async (req, res) => {
    const { area, ...input } = req.body;
    res.json(await announce(input, area));
  }),
);

/** POST /announcements/preview — How many would get it now (`{ audience }`); nothing is sent. */
internalRoutes.post(
  '/announcements/preview',
  requireServiceRole(SERVICE_ROLES.notifyWrite),
  validate(announcementPreviewBody),
  asyncHandler(async (req, res) => {
    res.json({ audience: (await audienceOf(req.body.area)).length });
  }),
);

/**
 * GET /players/:playerId/corporation[?corporationId=] — Corporation(s) and rank of a player.
 * With `corporationId`, returns that membership or null; without, the list of memberships.
 */
internalRoutes.get(
  '/players/:playerId/corporation',
  requireServiceRole(SERVICE_ROLES.corporationRead),
  validate(playerIdParams, 'params'),
  validate(corporationQueryOptional, 'query'),
  asyncHandler(async (req, res) => {
    const corporationId = req.query.corporationId as string | undefined;
    if (corporationId) {
      const membership = await getCorporationMembership(corporationId, req.params.playerId);
      res.json(membership ? { ...membership.corporation, rank: membership.rank } : null);
      return;
    }
    const memberships = await listCorporationMemberships(
      req.params.playerId,
      Number(req.query.limit),
      Number(req.query.offset),
    );
    res.json({
      ...memberships,
      items: memberships.items.map((m) => ({ ...m.corporation, rank: m.rank })),
    });
  }),
);

/**
 * GET /players/:playerId/group[?groupId=] — Group of a player (a player belongs to at
 * most one group). With `groupId`, returns that membership or null; without, the player's
 * single group or null.
 */
internalRoutes.get(
  '/players/:playerId/group',
  requireServiceRole(SERVICE_ROLES.groupRead),
  validate(playerIdParams, 'params'),
  validate(groupQueryOptional, 'query'),
  asyncHandler(async (req, res) => {
    const groupId = req.query.groupId as string | undefined;
    if (groupId) {
      const membership = await getGroupMembership(groupId, req.params.playerId);
      res.json(membership ? { group: membership.group, member: membership.member } : null);
      return;
    }
    const membership = await getPlayerGroup(req.params.playerId);
    res.json(membership ? { group: membership.group, member: membership.member } : null);
  }),
);

/** GET /groups/:groupId — Group summary with member count, or null when it does not exist. */
internalRoutes.get(
  '/groups/:groupId',
  requireServiceRole(SERVICE_ROLES.groupRead),
  validate(groupIdParams, 'params'),
  asyncHandler(async (req, res) => {
    res.json(await getGroupSummary(req.params.groupId));
  }),
);

/**
 * GET /players?search=&playerIds=&limit= — Resolve profiles by display-name substring
 * and/or explicit ids (trusted services that only store opaque player ids). When `search`
 * is empty, only the given ids are resolved.
 */
internalRoutes.get(
  '/players',
  requireServiceRole(SERVICE_ROLES.profileRead),
  validate(internalProfileQuery, 'query'),
  asyncHandler(async (req, res) => {
    const search = String(req.query.search ?? '');
    const playerIds = req.query.playerIds as string[];
    const limit = Number(req.query.limit);
    const offset = Number(req.query.offset);
    if (!search) {
      res.json(await getProfilesByIds(playerIds, limit, offset));
      return;
    }
    const results = await searchProfiles(search, limit, offset);
    res.json({
      ...results,
      items: results.items.map((p) => ({ playerId: p.playerId, displayName: p.displayName, entityType: p.entityType })),
    });
  }),
);

/** GET /players/:playerId/sanctions — Active sanctions (for the game server to enforce mutes/bans). */
internalRoutes.get(
  '/players/:playerId/sanctions',
  requireServiceRole(SERVICE_ROLES.sanctionsRead),
  validate(playerIdParams, 'params'),
  asyncHandler(async (req, res) => {
    res.json(await listActiveSanctions(req.params.playerId));
  }),
);

/** POST /reputation/rehabilitate — Run one rehabilitation pass now. */
internalRoutes.post(
  '/reputation/rehabilitate',
  requireServiceRole(SERVICE_ROLES.reputationWrite),
  asyncHandler(async (_req, res) => {
    res.json({ rehabilitated: await rehabilitate() });
  }),
);

/** POST /encounters — Record that two players met. */
internalRoutes.post(
  '/encounters',
  requireServiceRole(SERVICE_ROLES.reputationWrite),
  validate(encounterBody),
  asyncHandler(async (req, res) => {
    await recordEncounter(req.body.playerId, req.body.otherPlayerId);
    res.status(204).send();
  }),
);

// ── Authorization (policy decision point) ───────────────────────────────────

/**
 * POST /authorize — Does `playerId` hold `action` on `holderType`/`holderId`?
 * Accepts one check or `{ checks: [...] }` (up to 50) and always answers 200: a refusal
 * is a result (`allowed: false`, `reason: not_member | missing_permission`), never an
 * error, so a batch never loses its other answers. Callers map `reason` onto their own
 * error codes and messages.
 */
internalRoutes.post(
  '/authorize',
  requireServiceRole(SERVICE_ROLES.authorize),
  validate(authorizeBody),
  asyncHandler(async (req, res) => {
    if (Array.isArray(req.body.checks)) {
      res.json({ results: await authorizeAll(req.body.checks) });
      return;
    }
    res.json(await authorize(req.body));
  }),
);

/** GET /permissions/catalog — Every catalogued action and its rules, localized. */
internalRoutes.get(
  '/permissions/catalog',
  requireServiceRole(SERVICE_ROLES.authorize),
  asyncHandler(async (_req, res) => {
    res.json({ actions: permissionCatalog() });
  }),
);
