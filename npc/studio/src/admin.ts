// The admin panel the studio links to (`NPC_CLIENT_ADMIN_URL`, the cluster client's, given by
// `GET /api/auth`): an NPC's moderation lives there, its life here (ADR 0027 of the panel).
let base: string | null = null;

export function setAdminUrl(url: string | null | undefined) {
  base = url ? url.replace(/\/+$/, '') : null;
}

/** The panel's address for a page of it (`/npcs/<id>?tab=moderation`); null without a panel. */
export function adminLink(path = '/'): string | null {
  return base ? `${base}${path}` : null;
}

/** An NPC's moderation in the panel. */
export const moderationLink = (id: string) => adminLink(`/npcs/${encodeURIComponent(id)}?tab=moderation`);
