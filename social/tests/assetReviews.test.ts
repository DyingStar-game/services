/**
 * Asset reviews kept in a Discord forum: the list read from the posts' tags (any reopening beats
 * Validated), the history read back from the posts' messages, and the writes of a reviewer (role
 * `asset-reviewer`): a post opened or moved to its new tag, archived at Validated, the authors
 * mentioned on To fix and Refused only. Discord is a stubbed `fetch`: nothing leaves the test.
 */
import type { AddressInfo } from 'net';
import type { Server } from 'http';
import express from 'express';
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';

const review = vi.hoisted(() => ({
  forumId: '500',
  botToken: 'bot-secret',
  repoUrl: 'https://github.com/DyingStar-game/DyingStar',
  repoBranch: 'develop',
  // The reviewers' realm: never reached here (the dev bypass stands for its token).
  oidc: { issuer: 'https://auth.test/realms/dyingstar-tools', jwksUrl: '', clientId: 'dyingstar-editor' },
}));

vi.mock('../src/config/env.js', async (importOriginal) => {
  const original = await importOriginal<typeof import('../src/config/env.js')>();
  return { env: { ...original.env, authDevBypass: true, assetReviews: review } };
});
vi.mock('../src/services/sanctions.service.js', () => ({ getBlockingSanction: async () => null }));

const { errorHandler } = await import('../src/middleware/errorHandler.js');
const { assetReviewsRoutes } = await import('../src/routes/assetReviews.routes.js');
const service = await import('../src/services/assetReviews.service.js');

const REVIEWER = { id: '9a8b7c6d-5e4f-4a3b-b2c1-0d9e8f7a6b5c', name: 'CornichonSubtile' };
const JPEG = Buffer.from([0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10]).toString('base64');
const CRATE = 'res://assets/_universe/props/containers/pallet_crate_120x80x100.glb';
const FINGERPRINT = '0123456789abcdef0123456789abcdef';
/** The forum's tags: the four statuses, and one that says nothing of where an asset stands. */
const FORUM_TAGS = [
  { id: '81', name: 'en attente', emoji_name: '🟦' },
  { id: '82', name: 'validé', emoji_name: '🟩' },
  { id: '83', name: 'à corriger', emoji_name: '🟧' },
  { id: '84', name: 'refusé', emoji_name: '🟥' },
  { id: '85', name: 'véhicules', emoji_name: null },
];

let server: Server;
let baseUrl: string;
const realFetch = globalThis.fetch;
let forumTags: unknown[] = FORUM_TAGS;
let active: unknown[] = [];
let archived: unknown[] = [];
let messages: Record<string, unknown[]> = {};
let discordDown = false;
/** Every call that reached "Discord". */
let calls: { method: string; path: string; authorization: string; body: unknown }[] = [];

function discord(url: string, init: RequestInit = {}): Response {
  const path = url.replace('https://discord.com/api/v10', '');
  const method = init.method ?? 'GET';
  const body = init.body instanceof FormData ? init.body : init.body ? JSON.parse(String(init.body)) : undefined;
  calls.push({ method, path, authorization: String((init.headers as Record<string, string>).authorization), body });
  if (discordDown) return new Response('{}', { status: 500 });
  if (method === 'GET' && path === '/channels/500') return Response.json({ id: '500', guild_id: '900', available_tags: forumTags });
  if (method === 'GET' && path === '/guilds/900/threads/active') return Response.json({ threads: active });
  if (method === 'GET' && path.startsWith('/channels/500/threads/archived/public')) {
    return Response.json({ threads: archived, has_more: false });
  }
  const starter = /^\/channels\/(\d+)\/messages\/(\d+)$/.exec(path);
  if (method === 'GET' && starter) return Response.json((messages[starter[1]] ?? [])[0] ?? {});
  const history = /^\/channels\/(\d+)\/messages\?/.exec(path);
  if (method === 'GET' && history) return Response.json(messages[history[1]] ?? []);
  if (method === 'POST' && path === '/channels/500/threads') return Response.json({ id: '7001', parent_id: '500' });
  if (method === 'POST' && /^\/channels\/\d+\/messages$/.test(path)) return Response.json({ id: '7101' });
  if (method === 'PATCH') return Response.json({ id: path.split('/')[2] });
  return new Response('{}', { status: 404 });
}

function post(id: string, name: string, tags: string[], archivedPost = false) {
  return { id, name, parent_id: '500', applied_tags: tags, thread_metadata: { archived: archivedPost, archive_timestamp: '2026-12-01T10:00:00Z' } };
}

async function list(): Promise<{ status: number; body: any }> {
  const res = await realFetch(`${baseUrl}/api/asset-reviews`);
  return { status: res.status, body: await res.json() };
}

async function history(asset: string, roles: string | null = 'asset-viewer'): Promise<{ status: number; body: any }> {
  const headers: Record<string, string> = roles === null ? {} : { 'x-player-id': REVIEWER.id, 'x-player-roles': roles };
  const res = await realFetch(`${baseUrl}/api/asset-reviews/history?asset=${encodeURIComponent(asset)}`, { headers });
  return { status: res.status, body: await res.json() };
}

async function write(body: unknown, roles = 'asset-reviewer'): Promise<{ status: number; body: any }> {
  const res = await realFetch(`${baseUrl}/api/asset-reviews`, {
    method: 'POST',
    headers: { 'content-type': 'application/json', 'x-player-id': REVIEWER.id, 'x-player-name': REVIEWER.name, 'x-player-roles': roles },
    body: JSON.stringify(body),
  });
  return { status: res.status, body: await res.json().catch(() => null) };
}

function writes() {
  return calls.filter((call) => call.method !== 'GET');
}

function payloadOf(call: { body: unknown }): any {
  return JSON.parse(String((call.body as FormData).get('payload_json')));
}

beforeAll(async () => {
  const app = express();
  app.use(express.json({ limit: '12mb' }));
  app.use('/api/asset-reviews', assetReviewsRoutes);
  app.use(errorHandler);
  server = await new Promise<Server>((resolve) => {
    const listening = app.listen(0, () => resolve(listening));
  });
  baseUrl = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
});

afterAll(() => {
  server.close();
});

beforeEach(() => {
  Object.assign(review, { forumId: '500', botToken: 'bot-secret' });
  forumTags = FORUM_TAGS;
  active = [];
  archived = [];
  messages = {};
  discordDown = false;
  calls = [];
  service.resetAssetReviews();
  vi.spyOn(console, 'error').mockImplementation(() => undefined);
  vi.spyOn(console, 'log').mockImplementation(() => undefined);
  vi.stubGlobal('fetch', vi.fn(async (url: string, init?: RequestInit) => discord(String(url), init)));
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('names and tags', () => {
  it('names a post after the asset, keeping the end of a path too long', () => {
    expect(service.postName(CRATE)).toBe('assets/_universe/props/containers/pallet_crate_120x80x100.glb');
    const long = `res://assets/${'deep/'.repeat(25)}crate.glb`;
    const name = service.postName(long);
    expect(name).toHaveLength(100);
    expect(name.startsWith('…')).toBe(true);
    expect(name.endsWith('/crate.glb')).toBe(true);
  });

  it('reads the asset of a post from its name, not from a cut one or a chat', () => {
    expect(service.assetOfName('assets/x/crate.glb')).toBe('res://assets/x/crate.glb');
    expect(service.assetOfName('assets/Universal Animation Library/UAL1.blend')).toBe('res://assets/Universal Animation Library/UAL1.blend');
    expect(service.assetOfName('…/deep/crate.glb')).toBeNull();
    expect(service.assetOfName('How do we name the LODs?')).toBeNull();
  });

  it('reads where an asset stands from its tags: any reopening beats Validated', () => {
    const { statusOfTag, tagOf } = service.statusTags(FORUM_TAGS);
    expect([...tagOf.entries()]).toEqual([['PENDING', '81'], ['VALIDATED', '82'], ['TO_FIX', '83'], ['REFUSED', '84']]);
    expect(service.statusOf(undefined, statusOfTag)).toBe('PENDING');
    expect(service.statusOf(['85'], statusOfTag)).toBe('PENDING');
    expect(service.statusOf(['82'], statusOfTag)).toBe('VALIDATED');
    expect(service.statusOf(['82', '83'], statusOfTag)).toBe('TO_FIX');
    expect(service.statusOf(['82', '81'], statusOfTag)).toBe('PENDING');
    expect(service.tagsAfter(['85', '83'], statusOfTag, '82')).toEqual(['85', '82']);
  });
});

describe('GET /api/asset-reviews', () => {
  it('lists the assets of the forum, active and archived, with where they stand', async () => {
    const long = `res://assets/${'deep/'.repeat(25)}crate.glb`;
    active = [
      post('6001', 'assets/x/truck.glb', ['83']),
      post('6002', 'How do we name the LODs?', []),
      { ...post('6003', 'assets/x/elsewhere.glb', ['82']), parent_id: '777' },
      post('6005', service.postName(long), ['84']),
    ];
    archived = [post('6004', 'assets/x/crate.glb', ['82'], true)];
    messages = { '6005': [{ id: '6005', timestamp: '', author: { id: '1', bot: true }, embeds: [{ title: '🟥 Refused', fields: [{ name: 'File', value: `[${long}](https://x)` }] }] }] };
    const { status, body } = await list();
    expect(status).toBe(200);
    expect(body.enabled).toBe(true);
    expect(body.reviews).toEqual([
      { asset: long, status: 'REFUSED', post_id: '6005', url: 'https://discord.com/channels/900/6005' },
      { asset: 'res://assets/x/crate.glb', status: 'VALIDATED', post_id: '6004', url: 'https://discord.com/channels/900/6004' },
      { asset: 'res://assets/x/truck.glb', status: 'TO_FIX', post_id: '6001', url: 'https://discord.com/channels/900/6001' },
    ]);
    expect(calls.every((call) => call.authorization === 'Bot bot-secret')).toBe(true);
    const count = calls.length;
    await list();
    expect(calls).toHaveLength(count); // kept a while: Discord is not asked at each pull request
  });

  it('takes the newest post of an asset posted twice', async () => {
    active = [post('6010', 'assets/x/crate.glb', ['83']), post('6020', 'assets/x/crate.glb', ['82'])];
    expect((await list()).body.reviews).toEqual([
      { asset: 'res://assets/x/crate.glb', status: 'VALIDATED', post_id: '6020', url: 'https://discord.com/channels/900/6020' },
    ]);
  });

  it('says it is off without a forum, and never answers a list it could not read', async () => {
    review.forumId = '';
    expect((await list()).body).toEqual({ enabled: false, reviews: [] });
    expect(calls).toHaveLength(0);
    review.forumId = '500';
    discordDown = true;
    const down = await list();
    expect(down.status).toBe(502);
    expect(down.body.error).toBe('ASSET_REVIEWS_UPSTREAM');
    expect(JSON.stringify(down.body)).not.toContain('bot-secret');
  });
});

describe('GET /api/asset-reviews/history', () => {
  it('reads back the decisions and comments of the tool, and the words of the team', async () => {
    active = [post('6001', 'assets/x/crate.glb', ['83'])];
    messages = {
      '6001': [
        { id: '6103', type: 0, timestamp: '2026-12-03T10:02:00Z', author: { id: '2', username: 'mapper', global_name: 'Mapper' }, content: 'Fixed on my side, re-exporting.', attachments: [] },
        { id: '6102', type: 18, timestamp: '2026-12-03T10:01:30Z', author: { id: '1', bot: true }, content: '' },
        {
          id: '6101',
          type: 0,
          timestamp: '2026-12-03T10:01:00Z',
          author: { id: '1', bot: true },
          embeds: [{
            title: '🟧 To fix',
            description: 'LOD2 is the same as LOD3.',
            fields: [
              { name: 'Reviewer', value: 'CornichonSubtile' },
              { name: 'File', value: '[res://assets/x/crate.glb](https://x)' },
              { name: 'Fingerprint', value: `\`${FINGERPRINT}\`` },
              { name: 'Commit', value: '`be34b230`' },
              { name: 'Issues', value: '• LOD_SAME: two levels alike\n• NO_COLLISION' },
            ],
          }],
          attachments: [{ url: 'https://cdn/capture-1.jpg', content_type: 'image/jpeg' }],
        },
      ],
    };
    const { status, body } = await history('res://assets/x/crate.glb');
    expect(status).toBe(200);
    expect(body.status).toBe('TO_FIX');
    expect(body.url).toBe('https://discord.com/channels/900/6001');
    expect(body.entries).toEqual([
      {
        date: '2026-12-03T10:01:00Z', author: 'CornichonSubtile', status: 'TO_FIX', text: 'LOD2 is the same as LOD3.',
        fingerprint: FINGERPRINT, commit: 'be34b230', issues: ['LOD_SAME', 'NO_COLLISION'],
        captures: ['https://cdn/capture-1.jpg'], from_tool: true,
      },
      {
        date: '2026-12-03T10:02:00Z', author: 'Mapper', status: null, text: 'Fixed on my side, re-exporting.',
        fingerprint: null, commit: null, issues: [], captures: [], from_tool: false,
      },
    ]);
  });

  it('has no status for an asset with no post yet, and refuses what is not an asset path', async () => {
    expect((await history('res://assets/x/new.glb')).body).toEqual({
      enabled: true, asset: 'res://assets/x/new.glb', status: null, post_id: null, url: null, entries: [],
    });
    expect((await history('assets/x/new.glb')).status).toBe(400);
    expect((await history('res://assets/../secrets.glb')).status).toBe(400);
  });

  it("is read with an account of the reviewers' realm only, never by anyone: the team's words are in it", async () => {
    active = [post('6001', 'assets/x/crate.glb', ['83'])];
    messages = { '6001': [{ id: '6103', type: 0, timestamp: '2026-12-03T10:02:00Z', author: { id: '2', username: 'mapper' }, content: 'Private words.', attachments: [] }] };
    const anonymous = await history('res://assets/x/crate.glb', null);
    expect(anonymous.status).toBe(401);
    expect(JSON.stringify(anonymous.body)).not.toContain('Private words');
    const noRole = await history('res://assets/x/crate.glb', '');
    expect(noRole.status).toBe(403);
    expect(noRole.body.error).toBe('ASSET_REVIEWS_READ_FORBIDDEN');
    expect((await history('res://assets/x/crate.glb', 'asset-viewer')).status).toBe(200);
    expect((await history('res://assets/x/crate.glb', 'asset-reviewer')).status).toBe(200);
    // Where it stands stays public: the list carries no message.
    const listed = await list();
    expect(listed.status).toBe(200);
    expect(JSON.stringify(listed.body)).not.toContain('Private words');
  });
});

describe('POST /api/asset-reviews', () => {
  it('opens the post of an asset reviewed the first time, under its status tag, mentioning its authors on To fix', async () => {
    const { status, body } = await write({
      asset: CRATE, status: 'TO_FIX', comment: 'LOD2 is the same as LOD3. @everyone', fingerprint: FINGERPRINT,
      commit: 'be34b230', issues: [{ code: 'LOD_SAME', severity: 'warning', description: 'two levels alike' }],
      captures: [JPEG, JPEG], authors: ['123456789012345678', '123456789012345678'],
    });
    expect(status).toBe(201);
    expect(body).toEqual({ delivered: true, status: 'TO_FIX', post_id: '7001', url: 'https://discord.com/channels/900/7001' });
    expect(writes()).toHaveLength(1);
    const call = writes()[0];
    expect(call.path).toBe('/channels/500/threads');
    const payload = payloadOf(call);
    expect(payload.name).toBe('assets/_universe/props/containers/pallet_crate_120x80x100.glb');
    expect(payload.applied_tags).toEqual(['83']);
    expect(payload.message.content).toBe('<@123456789012345678>');
    expect(payload.message.allowed_mentions).toEqual({ parse: [], users: ['123456789012345678'] });
    const embed = payload.message.embeds[0];
    expect(embed.title).toBe('🟧 To fix');
    expect(embed.description).toBe('LOD2 is the same as LOD3. @everyone');
    expect(embed.fields).toContainEqual({ name: 'Reviewer', value: 'CornichonSubtile', inline: true });
    expect(embed.fields).toContainEqual({
      name: 'File',
      value: `[${CRATE}](https://github.com/DyingStar-game/DyingStar/blob/develop/assets/_universe/props/containers/pallet_crate_120x80x100.glb)`,
    });
    expect(embed.fields).toContainEqual({ name: 'Issues', value: '• LOD_SAME: two levels alike' });
    expect(embed.image).toEqual({ url: 'attachment://capture-1.jpg' });
    const names = [0, 1].map((index) => ((call.body as FormData).get(`files[${index}]`) as File).name);
    expect(names).toEqual(['capture-1.jpg', 'capture-2.jpg']);
  });

  it('moves the post to Validated: its status tag replaced, the others kept, then archived, nobody mentioned', async () => {
    active = [post('6001', 'assets/_universe/props/containers/pallet_crate_120x80x100.glb', ['85', '83'])];
    expect((await write({ asset: CRATE, status: 'VALIDATED', authors: ['123456789012345678'] })).status).toBe(201);
    expect(writes().map((call) => [call.method, call.path])).toEqual([
      ['PATCH', '/channels/6001'],
      ['POST', '/channels/6001/messages'],
      ['PATCH', '/channels/6001'],
    ]);
    expect(writes()[0].body).toEqual({ archived: false, applied_tags: ['85', '82'] });
    expect(payloadOf(writes()[1]).allowed_mentions).toEqual({ parse: [], users: [] });
    expect(payloadOf(writes()[1]).content).toBeUndefined();
    expect(writes()[2].body).toEqual({ archived: true });
  });

  it('adds a comment to a Validated post without changing its tag, and puts it away again', async () => {
    archived = [post('6004', 'assets/_universe/props/containers/pallet_crate_120x80x100.glb', ['82'], true)];
    const { body } = await write({ asset: CRATE, comment: 'Seen in game: fine.' });
    expect(body.status).toBe('VALIDATED');
    expect(writes()[0].body).toEqual({ archived: false });
    expect(payloadOf(writes()[1]).embeds[0].title).toBe('💬 Comment');
    expect(writes()[2].body).toEqual({ archived: true });
  });

  it('opens a Pending post for a comment on an asset nobody reviewed yet', async () => {
    await write({ asset: CRATE, comment: 'The handles look thin.' });
    expect(payloadOf(writes()[0]).applied_tags).toEqual(['81']);
  });

  it('is refused without the role, without an account, or saying nothing', async () => {
    const noRole = await write({ asset: CRATE, status: 'VALIDATED' }, '');
    expect(noRole.status).toBe(403);
    expect(noRole.body.error).toBe('ASSET_REVIEWS_FORBIDDEN');
    const anonymous = await realFetch(`${baseUrl}/api/asset-reviews`, {
      method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ asset: CRATE, status: 'VALIDATED' }),
    });
    expect(anonymous.status).toBe(401);
    expect((await write({ asset: CRATE })).status).toBe(400);
    expect((await write({ asset: CRATE, status: 'VALIDATED', fingerprint: 'not-md5' })).status).toBe(400);
    expect((await write({ asset: CRATE, captures: [Buffer.from('<svg>').toString('base64')] })).body.error).toBe('ASSET_REVIEWS_BAD_CAPTURE');
    expect(writes()).toHaveLength(0);
  });

  it('writes nothing to a forum that lacks a status tag, and says which', async () => {
    forumTags = FORUM_TAGS.filter((tag) => tag.emoji_name !== '🟥');
    const { status, body } = await write({ asset: CRATE, status: 'REFUSED' });
    expect(status).toBe(503);
    expect(body.error).toBe('ASSET_REVIEWS_TAGS_MISSING');
    expect(body.message).toContain('🟥 Refused');
    expect(writes()).toHaveLength(0);
  });

  it('reads the forum again after a write: the new status is listed at once', async () => {
    await list();
    await write({ asset: CRATE, status: 'TO_FIX' });
    active = [post('7001', 'assets/_universe/props/containers/pallet_crate_120x80x100.glb', ['83'])];
    expect((await list()).body.reviews[0]).toMatchObject({ asset: CRATE, status: 'TO_FIX' });
  });
});
