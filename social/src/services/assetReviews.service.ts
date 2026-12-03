/**
 * Asset reviews: the validation of the game's 3D assets, decided in the Asset TurnTable (the Godot
 * editor's tool) and KEPT IN A DISCORD FORUM (`cc-assets-verif`), the one place the team reads it.
 *
 * One post per asset, named after the asset's path (`assets/x/crate.glb`). Where the asset stands is
 * the TAG of its post, known by the square that is the tag's emoji, whatever its name (as the bug
 * forum's, bugThreads.service.ts): blue Pending, green Validated, orange To fix, red Refused. A
 * person of the team may change the tag in Discord by hand: the tag is the truth, read again at
 * every list. A Validated post is archived (out of the active list) and comes back when the asset
 * is reopened.
 *
 * A reviewer (realm role `asset-reviewer` of the reviewers' own realm, see `assetReviewerAuth`)
 * writes through this service, which alone holds the bot: the editor and the repository never see
 * the token. Each decision or comment is a message of the
 * post, an embed whose fields the history reads back (reviewer, file fingerprint, commit, issues);
 * on To fix and Refused the asset's authors are mentioned, and nobody else can be.
 *
 * Reading is public (the game's pull requests ask whether an asset they change is Validated).
 * Nothing is stored here: the forum is read from Discord and kept a couple of minutes in memory.
 */
import { env } from '../config/env.js';
import { HttpError } from '../lib/httpError.js';
import { imageAttachment, type ImageAttachment } from '../lib/imageAttachment.js';
import type { AuthenticatedPlayer } from '../middleware/auth.js';

const DISCORD_API = 'https://discord.com/api/v10';
/** How long the list of posts read from Discord is served again (ms). */
const LIST_TTL_MS = 120_000;
/** How long the forum's tags are trusted before being read again (ms): an admin may add one. */
const FORUM_TTL_MS = 600_000;
/** Discord's limit on a post's name. */
const POST_NAME_MAX = 100;
/** Pages of archived posts read at most (100 posts a page). */
const ARCHIVED_PAGES_MAX = 30;
/** Messages of a post read back at most for its history. */
const HISTORY_MESSAGES_MAX = 300;
/** Discord limits: an embed's description, a field's value. */
const EMBED_DESCRIPTION_MAX = 4096;
const EMBED_FIELD_VALUE_MAX = 1024;
/** Captures one message may carry, the most each may weigh, and all of them. */
export const CAPTURES_MAX = 4;
const CAPTURE_MAX_BYTES = 4 * 1024 * 1024;
const CAPTURES_TOTAL_MAX_BYTES = 8 * 1024 * 1024;
/** Authors a decision may mention at most. */
export const AUTHORS_MAX = 5;
/** Issues of the quality check a decision may carry. */
export const ISSUES_MAX = 30;
/** The realm role that may write a decision (and read the history). */
export const ASSET_REVIEWER_ROLE = 'asset-reviewer';
/** The realm role that may read an asset's history (its post's messages) without writing. */
export const ASSET_VIEWER_ROLE = 'asset-viewer';

export const ASSET_STATUSES = ['PENDING', 'VALIDATED', 'TO_FIX', 'REFUSED'] as const;
export type AssetStatus = (typeof ASSET_STATUSES)[number];
const STATUS_MARKS: Record<AssetStatus, string> = { PENDING: '🟦', VALIDATED: '🟩', TO_FIX: '🟧', REFUSED: '🟥' };
const STATUS_LABELS: Record<AssetStatus, string> = {
  PENDING: 'Pending',
  VALIDATED: 'Validated',
  TO_FIX: 'To fix',
  REFUSED: 'Refused',
};
const STATUS_COLOURS: Record<AssetStatus, number> = {
  PENDING: 0x3b82f6,
  VALIDATED: 0x22c55e,
  TO_FIX: 0xf59e0b,
  REFUSED: 0xef4444,
};
/**
 * The status of a post that carries several tags, the first found winning: any reopening beats
 * Validated, so a tag added by hand without taking the green one off unlocks the asset.
 */
const STATUS_PRECEDENCE: AssetStatus[] = ['REFUSED', 'TO_FIX', 'PENDING', 'VALIDATED'];
/** What opens the title of a comment's message (no decision). */
const COMMENT_MARK = '💬';
const COMMENT_COLOUR = 0x9ca3af;
/** Names of the embed fields the history reads back. */
const FIELD = { reviewer: 'Reviewer', file: 'File', fingerprint: 'Fingerprint', commit: 'Commit', issues: 'Issues' };

export interface AssetIssue {
  code: string;
  severity?: string;
  description?: string;
}

export interface AssetReviewInput {
  /** The asset, as the project names it: `res://assets/x/crate.glb`. */
  asset: string;
  /** The decision; none for a comment alone. */
  status?: AssetStatus;
  comment?: string;
  /** What the TurnTable's quality check saw then. */
  issues?: AssetIssue[];
  /** MD5 of the asset's file the decision was made on. */
  fingerprint?: string;
  /** The game commit the reviewer looked at. */
  commit?: string;
  /** Captures, base64 (JPEG or PNG). */
  captures?: string[];
  /** Discord ids of the asset's authors (its credit file), mentioned on To fix and Refused. */
  authors?: string[];
}

/** An asset that has a post, as the list gives it. */
export interface AssetReview {
  asset: string;
  status: AssetStatus;
  post_id: string;
  url: string;
}

/** A decision, a comment or a message of the team in an asset's post. */
export interface ReviewEntry {
  date: string;
  author: string;
  /** The decision; null for a comment. */
  status: AssetStatus | null;
  text: string;
  fingerprint: string | null;
  commit: string | null;
  /** Codes of the issues the quality check saw. */
  issues: string[];
  /** URLs of the pictures attached. */
  captures: string[];
  /** Written through the TurnTable (the bot), or by a person in Discord. */
  from_tool: boolean;
}

interface DiscordTag {
  id: string;
  name?: string;
  emoji_name?: string | null;
}

interface DiscordThread {
  id: string;
  name?: string;
  parent_id?: string | null;
  applied_tags?: string[];
  thread_metadata?: { archived?: boolean; locked?: boolean; archive_timestamp?: string };
}

interface DiscordEmbed {
  title?: string;
  description?: string;
  fields?: { name: string; value: string }[];
}

interface DiscordMessage {
  id: string;
  type?: number;
  content?: string;
  timestamp: string;
  author?: { id: string; username?: string; global_name?: string | null; bot?: boolean };
  embeds?: DiscordEmbed[];
  attachments?: { url: string; filename?: string; content_type?: string }[];
}

/** The forum and what its tags stand for. */
interface Forum {
  id: string;
  guildId: string;
  tagOf: Map<AssetStatus, string>;
  statusOfTag: Map<string, AssetStatus>;
  at: number;
}

/** An asset's post as read from Discord. */
interface Post {
  asset: string;
  id: string;
  status: AssetStatus;
  archived: boolean;
  appliedTags: string[];
}

let forum: Forum | null = null;
let cached: { at: number; posts: Map<string, Post> } | null = null;
let reading: Promise<Map<string, Post>> | null = null;
/** The asset a post of a cut name stands for, read once from its first message. */
const assetOfPost = new Map<string, string>();
/** The history of a post, by post id, kept as long as the list. */
const histories = new Map<string, { at: number; entries: ReviewEntry[] }>();

/** Whether asset reviews are kept on this environment. */
export function assetReviewsEnabled(): boolean {
  return env.assetReviews.forumId !== '' && env.assetReviews.botToken !== '';
}

/** Forgets the forum, the list and the histories (tests, and after a write). */
export function resetAssetReviews(): void {
  forum = null;
  forgetPosts();
  assetOfPost.clear();
}

function forgetPosts(): void {
  cached = null;
  reading = null;
  histories.clear();
}

function clip(text: string, max: number): string {
  return text.length <= max ? text : `${text.slice(0, max - 1)}…`;
}

/**
 * The name of [asset]'s post: its path without `res://`. A path longer than a post's name keeps its
 * end (the file's name), after an ellipsis; its first message then holds the whole path. Pure.
 */
export function postName(asset: string): string {
  const path = asset.replace(/^res:\/\//, '');
  return path.length <= POST_NAME_MAX ? path : `…${path.slice(path.length - (POST_NAME_MAX - 1))}`;
}

/**
 * The asset a post's [name] stands for: `res://` + the name when it reads as a path with a file at
 * its end; null for a cut name (its first message says) or a post that is not an asset's. Pure.
 */
export function assetOfName(name: string | undefined): string | null {
  if (!name || name.startsWith('…')) return null;
  return /^[^\n]+\/[^/\n]+\.[A-Za-z0-9]{1,8}$/.test(name) ? `res://${name}` : null;
}

/** The status each tag of [tags] stands for, and the tag of each status: those whose emoji is a status square. Pure. */
export function statusTags(tags: DiscordTag[] | undefined): {
  tagOf: Map<AssetStatus, string>;
  statusOfTag: Map<string, AssetStatus>;
} {
  const tagOf = new Map<AssetStatus, string>();
  const statusOfTag = new Map<string, AssetStatus>();
  for (const tag of tags ?? []) {
    const status = ASSET_STATUSES.find((candidate) => STATUS_MARKS[candidate] === tag.emoji_name);
    if (status && !tagOf.has(status)) {
      tagOf.set(status, tag.id);
      statusOfTag.set(tag.id, status);
    }
  }
  return { tagOf, statusOfTag };
}

/** Where an asset stands from the tags of its post (STATUS_PRECEDENCE); Pending with none. Pure. */
export function statusOf(appliedTags: string[] | undefined, statusOfTag: ReadonlyMap<string, AssetStatus>): AssetStatus {
  const present = new Set((appliedTags ?? []).map((id) => statusOfTag.get(id)));
  return STATUS_PRECEDENCE.find((status) => present.has(status)) ?? 'PENDING';
}

/** The tags of a post moved to [status]: its status tags replaced by [statusTag], the others kept. Pure. */
export function tagsAfter(appliedTags: string[] | undefined, statusOfTag: ReadonlyMap<string, AssetStatus>, statusTag: string): string[] {
  return [...(appliedTags ?? []).filter((id) => !statusOfTag.has(id)), statusTag];
}

/** Where the file of [asset] is read on GitHub. */
function fileUrl(asset: string): string {
  const path = asset.replace(/^res:\/\//, '').split('/').map(encodeURIComponent).join('/');
  return `${env.assetReviews.repoUrl}/blob/${env.assetReviews.repoBranch}/${path}`;
}

/**
 * The message of a decision or a comment: an embed whose title is the status (its square and
 * label) or a comment's mark, the reviewer's words, and the fields the history reads back; the
 * first capture as its picture. The authors are mentioned on To fix and Refused only, and the
 * mentions allowed are theirs: `@everyone` in a comment stays text. Pure but for the date.
 */
export function reviewMessage(input: AssetReviewInput, reviewer: string, captureNames: string[]): Record<string, unknown> {
  const status = input.status;
  const fields: { name: string; value: string; inline?: boolean }[] = [
    { name: FIELD.reviewer, value: clip(reviewer, EMBED_FIELD_VALUE_MAX), inline: true },
    { name: FIELD.file, value: clip(`[${input.asset}](${fileUrl(input.asset)})`, EMBED_FIELD_VALUE_MAX) },
  ];
  if (input.fingerprint) fields.push({ name: FIELD.fingerprint, value: `\`${input.fingerprint}\``, inline: true });
  if (input.commit) fields.push({ name: FIELD.commit, value: `\`${input.commit}\``, inline: true });
  if (input.issues && input.issues.length > 0) {
    const lines = input.issues.map((issue) => `• ${issue.code}${issue.description ? `: ${issue.description}` : ''}`);
    fields.push({ name: FIELD.issues, value: clip(lines.join('\n'), EMBED_FIELD_VALUE_MAX) });
  }
  const comment = (input.comment ?? '').trim();
  const embed: Record<string, unknown> = {
    title: status ? `${STATUS_MARKS[status]} ${STATUS_LABELS[status]}` : `${COMMENT_MARK} Comment`,
    ...(comment ? { description: clip(comment, EMBED_DESCRIPTION_MAX) } : {}),
    fields,
    color: status ? STATUS_COLOURS[status] : COMMENT_COLOUR,
    timestamp: new Date().toISOString(),
    ...(captureNames.length > 0 ? { image: { url: `attachment://${captureNames[0]}` } } : {}),
  };
  const mentioned = status === 'TO_FIX' || status === 'REFUSED' ? [...new Set(input.authors ?? [])] : [];
  return {
    ...(mentioned.length > 0 ? { content: mentioned.map((id) => `<@${id}>`).join(' ') } : {}),
    embeds: [embed],
    allowed_mentions: { parse: [], users: mentioned },
  };
}

function strip(value: string | undefined): string | null {
  const text = (value ?? '').replace(/`/g, '').trim();
  return text === '' ? null : text;
}

/**
 * A message of a post as an entry of its history: a decision or a comment the tool wrote (read
 * back from its embed), or what a person of the team wrote there; null for anything else (Discord's
 * own notices, the bot's other messages). Pure.
 */
export function entryOf(message: DiscordMessage): ReviewEntry | null {
  if (message.type !== undefined && message.type !== 0 && message.type !== 19) return null;
  const captures = (message.attachments ?? [])
    .filter((file) => (file.content_type ?? '').startsWith('image/'))
    .map((file) => file.url);
  if (message.author?.bot) {
    const embed = message.embeds?.[0];
    const title = embed?.title ?? '';
    const status = ASSET_STATUSES.find((candidate) => title.startsWith(STATUS_MARKS[candidate])) ?? null;
    if (!embed || (status === null && !title.startsWith(COMMENT_MARK))) return null;
    const field = (name: string) => embed.fields?.find((candidate) => candidate.name === name)?.value;
    return {
      date: message.timestamp,
      author: field(FIELD.reviewer) ?? '',
      status,
      text: embed.description ?? '',
      fingerprint: strip(field(FIELD.fingerprint)),
      commit: strip(field(FIELD.commit)),
      issues: (field(FIELD.issues) ?? '')
        .split('\n')
        .map((line) => line.replace(/^•\s*/, '').split(':')[0].trim())
        .filter(Boolean),
      captures,
      from_tool: true,
    };
  }
  const text = (message.content ?? '').trim();
  if (text === '' && captures.length === 0) return null;
  return {
    date: message.timestamp,
    author: message.author?.global_name || message.author?.username || '',
    status: null,
    text,
    fingerprint: null,
    commit: null,
    issues: [],
    captures,
    from_tool: false,
  };
}

/** The asset a message names in its File field: `[res://…](link)`. Pure. */
export function assetInMessage(message: DiscordMessage): string | null {
  const file = message.embeds?.[0]?.fields?.find((field) => field.name === FIELD.file)?.value ?? '';
  return /\[(res:\/\/[^\]]+)\]/.exec(file)?.[1] ?? null;
}

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/** A call to Discord as the bot; a rate limit is waited out once (5 s at most). */
async function discord<T>(method: string, path: string, body?: unknown, retried = false): Promise<T> {
  const headers: Record<string, string> = { authorization: `Bot ${env.assetReviews.botToken}` };
  let payload: FormData | string | undefined;
  if (body instanceof FormData) {
    payload = body;
  } else if (body !== undefined) {
    headers['content-type'] = 'application/json';
    payload = JSON.stringify(body);
  }
  const res = await fetch(`${DISCORD_API}${path}`, { method, headers, body: payload });
  if (res.status === 429 && !retried) {
    const answer = (await res.json().catch(() => ({}))) as { retry_after?: number };
    await sleep(Math.min(Number(answer.retry_after ?? 1), 5) * 1000);
    return discord<T>(method, path, body, true);
  }
  if (!res.ok) {
    throw new Error(`Discord answered ${res.status} to ${method} ${path}: ${clip(await res.text().catch(() => ''), 200)}`);
  }
  return (res.status === 204 ? undefined : await res.json()) as T;
}

/** The forum with its tags, read again every FORUM_TTL_MS. */
async function forumInfo(): Promise<Forum> {
  if (forum && Date.now() - forum.at < FORUM_TTL_MS) return forum;
  const id = env.assetReviews.forumId;
  const channel = await discord<{ guild_id?: string; available_tags?: DiscordTag[] }>('GET', `/channels/${id}`);
  if (!channel.guild_id) throw new Error('The asset forum names no guild');
  forum = { id, guildId: channel.guild_id, ...statusTags(channel.available_tags), at: Date.now() };
  return forum;
}

/** Every post of the forum: the active ones and the archived ones (the Validated). */
async function forumPosts(f: Forum): Promise<DiscordThread[]> {
  const active = await discord<{ threads?: DiscordThread[] }>('GET', `/guilds/${f.guildId}/threads/active`);
  const posts = (active.threads ?? []).filter((thread) => thread.parent_id === f.id);
  let before = '';
  for (let page = 0; page < ARCHIVED_PAGES_MAX; page++) {
    const query = before ? `&before=${encodeURIComponent(before)}` : '';
    const archived = await discord<{ threads?: DiscordThread[]; has_more?: boolean }>(
      'GET',
      `/channels/${f.id}/threads/archived/public?limit=100${query}`,
    );
    const threads = archived.threads ?? [];
    posts.push(...threads);
    before = threads[threads.length - 1]?.thread_metadata?.archive_timestamp ?? '';
    if (!archived.has_more || before === '') break;
  }
  return posts;
}

/** A Discord id is a number that grows with time: the oldest first. */
function oldestFirst(a: { id: string }, b: { id: string }): number {
  if (a.id.length !== b.id.length) return a.id.length - b.id.length;
  return a.id < b.id ? -1 : a.id > b.id ? 1 : 0;
}

/** The posts of the forum by asset; an asset posted twice is its newest post. */
async function readPosts(): Promise<Map<string, Post>> {
  const f = await forumInfo();
  const posts = new Map<string, Post>();
  for (const thread of (await forumPosts(f)).sort(oldestFirst)) {
    let asset = assetOfName(thread.name) ?? assetOfPost.get(thread.id) ?? null;
    if (!asset && thread.name?.startsWith('…')) {
      // A forum post's first message has the post's own id.
      asset = assetInMessage(await discord<DiscordMessage>('GET', `/channels/${thread.id}/messages/${thread.id}`));
      if (asset) assetOfPost.set(thread.id, asset);
    }
    if (!asset) continue;
    posts.set(asset, {
      asset,
      id: thread.id,
      status: statusOf(thread.applied_tags, f.statusOfTag),
      archived: thread.thread_metadata?.archived === true,
      appliedTags: thread.applied_tags ?? [],
    });
  }
  return posts;
}

/** The posts by asset, served from memory for LIST_TTL_MS. Throws 502 when Discord cannot be read. */
async function posts(): Promise<Map<string, Post>> {
  if (!assetReviewsEnabled()) {
    throw new HttpError(503, 'ASSET_REVIEWS_DISABLED', 'Asset reviews are not kept on this environment');
  }
  if (cached && Date.now() - cached.at < LIST_TTL_MS) return cached.posts;
  reading ??= readPosts()
    .then((read) => {
      cached = { at: Date.now(), posts: read };
      return read;
    })
    .finally(() => {
      reading = null;
    });
  try {
    return await reading;
  } catch (err) {
    // Never served stale or empty: the game's pull requests decide on this list.
    console.error(`Asset reviews not read from Discord: ${err instanceof Error ? err.message : String(err)}`);
    throw new HttpError(502, 'ASSET_REVIEWS_UPSTREAM', 'The asset reviews could not be read from Discord');
  }
}

function postUrl(postId: string): string {
  return `https://discord.com/channels/${forum?.guildId ?? '@me'}/${postId}`;
}

/** Every asset that has a post, with where it stands. `enabled: false` (and none) where reviews are off. */
export async function assetReviewList(): Promise<{ enabled: boolean; reviews: AssetReview[] }> {
  if (!assetReviewsEnabled()) return { enabled: false, reviews: [] };
  const reviews = [...(await posts()).values()]
    .map((post) => ({ asset: post.asset, status: post.status, post_id: post.id, url: postUrl(post.id) }))
    .sort((a, b) => (a.asset < b.asset ? -1 : a.asset > b.asset ? 1 : 0));
  return { enabled: true, reviews };
}

/** The messages of a post, oldest first, HISTORY_MESSAGES_MAX at most. */
async function postMessages(postId: string): Promise<DiscordMessage[]> {
  const messages: DiscordMessage[] = [];
  let before = '';
  while (messages.length < HISTORY_MESSAGES_MAX) {
    const page = await discord<DiscordMessage[]>(
      'GET',
      `/channels/${postId}/messages?limit=100${before ? `&before=${before}` : ''}`,
    );
    messages.push(...page);
    if (page.length < 100) break;
    before = page[page.length - 1].id;
  }
  return messages.sort(oldestFirst);
}

/**
 * Where [asset] stands and what was said of it: its status (null when it has no post yet), its
 * post, and the decisions, comments and messages of its post, oldest first.
 */
export async function assetReviewHistory(asset: string): Promise<{
  enabled: boolean;
  asset: string;
  status: AssetStatus | null;
  post_id: string | null;
  url: string | null;
  entries: ReviewEntry[];
}> {
  if (!assetReviewsEnabled()) return { enabled: false, asset, status: null, post_id: null, url: null, entries: [] };
  const post = (await posts()).get(asset);
  if (!post) return { enabled: true, asset, status: null, post_id: null, url: null, entries: [] };
  let history = histories.get(post.id);
  if (!history || Date.now() - history.at >= LIST_TTL_MS) {
    try {
      const entries = (await postMessages(post.id)).map(entryOf).filter((entry): entry is ReviewEntry => entry !== null);
      history = { at: Date.now(), entries };
      histories.set(post.id, history);
    } catch (err) {
      console.error(`Asset review history of ${asset} not read: ${err instanceof Error ? err.message : String(err)}`);
      throw new HttpError(502, 'ASSET_REVIEWS_UPSTREAM', 'The asset reviews could not be read from Discord');
    }
  }
  return { enabled: true, asset, status: post.status, post_id: post.id, url: postUrl(post.id), entries: history.entries };
}

/** The captures of [input] as attachments; 400 for one that is not a picture, or too heavy. */
function captureFiles(input: AssetReviewInput): ImageAttachment[] {
  const files = (input.captures ?? []).map((base64, index) => {
    const file = imageAttachment(base64, `capture-${index + 1}`, CAPTURE_MAX_BYTES);
    if (!file) {
      throw new HttpError(400, 'ASSET_REVIEWS_BAD_CAPTURE', 'Each capture must be a JPEG or PNG image under 4 MB');
    }
    return file;
  });
  if (files.reduce((sum, file) => sum + file.blob.size, 0) > CAPTURES_TOTAL_MAX_BYTES) {
    throw new HttpError(400, 'ASSET_REVIEWS_BAD_CAPTURE', 'The captures of a message must weigh under 8 MB together');
  }
  return files;
}

function multipart(payload: Record<string, unknown>, files: ImageAttachment[]): FormData {
  const form = new FormData();
  form.append('payload_json', JSON.stringify(payload));
  files.forEach((file, index) => form.append(`files[${index}]`, file.blob, file.name));
  return form;
}

/**
 * Writes a decision (a status) or a comment on [input.asset]'s post, opening the post when the asset
 * has none (as Pending for a comment). A decision replaces the post's status tag; a Validated post is
 * archived after its message, and a message on an archived post brings it back first.
 * @param player - The reviewer (from the token, never from the body); must hold ASSET_REVIEWER_ROLE.
 * @throws 503 when reviews are off or the forum lacks a status tag, 403 without the role, 400 for a
 *   bad capture, 502 when Discord refuses.
 */
export async function writeAssetReview(
  player: AuthenticatedPlayer,
  input: AssetReviewInput,
): Promise<{ delivered: true; status: AssetStatus; post_id: string; url: string }> {
  if (!assetReviewsEnabled()) {
    throw new HttpError(503, 'ASSET_REVIEWS_DISABLED', 'Asset reviews are not kept on this environment');
  }
  if (!player.roles.includes(ASSET_REVIEWER_ROLE)) {
    throw new HttpError(403, 'ASSET_REVIEWS_FORBIDDEN', `Writing an asset review takes the ${ASSET_REVIEWER_ROLE} role`);
  }
  const files = captureFiles(input);
  const known = await posts();
  const f = forum as Forum; // read by posts()
  const missing = ASSET_STATUSES.filter((status) => !f.tagOf.has(status));
  if (missing.length > 0) {
    const marks = missing.map((status) => `${STATUS_MARKS[status]} ${STATUS_LABELS[status]}`).join(', ');
    throw new HttpError(503, 'ASSET_REVIEWS_TAGS_MISSING', `The asset forum has no tag for: ${marks}`, { marks });
  }
  const post = known.get(input.asset);
  const status = input.status ?? post?.status ?? 'PENDING';
  const statusTag = f.tagOf.get(status) as string;
  const message = reviewMessage(input, player.username, files.map((file) => file.name));
  let postId: string;
  try {
    if (!post) {
      const created = await discord<DiscordThread>(
        'POST',
        `/channels/${f.id}/threads`,
        multipart({ name: postName(input.asset), applied_tags: [statusTag], message }, files),
      );
      postId = created.id;
    } else {
      postId = post.id;
      if (post.archived || input.status) {
        await discord('PATCH', `/channels/${postId}`, {
          archived: false,
          ...(input.status ? { applied_tags: tagsAfter(post.appliedTags, f.statusOfTag, statusTag) } : {}),
        });
      }
      await discord('POST', `/channels/${postId}/messages`, multipart(message, files));
    }
    if (status === 'VALIDATED') await discord('PATCH', `/channels/${postId}`, { archived: true });
  } catch (err) {
    forgetPosts();
    console.error(`Asset review of ${input.asset} by ${player.id} not written: ${err instanceof Error ? err.message : String(err)}`);
    throw new HttpError(502, 'ASSET_REVIEWS_UPSTREAM', 'The asset review could not be written to Discord');
  }
  forgetPosts();
  console.log(`Asset review of ${input.asset} by ${player.id}: ${input.status ?? 'comment'} (${files.length} capture(s))`);
  return { delivered: true, status, post_id: postId, url: postUrl(postId) };
}
