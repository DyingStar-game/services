/**
 * Economy, Social and Inventory in memory, behind `fetch`: same keys, same refusals as the real ones.
 */
interface Call {
  method: string;
  path: string;
  query: URLSearchParams;
  body: Record<string, unknown>;
}

export class Upstreams {
  balances = new Map<string, number>();
  treasuries = new Map<string, number>();
  standing: { playerId: string; domain: string; amount: number }[] = [];
  notifications: { playerId: string; type: string; data: Record<string, unknown> }[] = [];
  /** Paths (a part of them) that answer 500. */
  broken: string[] = [];
  /** Paths whose movement is made, but whose answer is lost. */
  lostAnswers: string[] = [];
  /** Who belongs to what: player -> ids of corporations and powers. */
  belongs = new Map<string, string[]>();
  /** The powers Social knows. */
  powers: { id: string; name: string; type: string; parentId: string | null }[] = [];
  /** The points of interest of the powers. */
  pois: Record<string, unknown>[] = [];
  /** The office somebody holds in their powers. */
  offices = new Map<string, string>();
  /** Simulated citizens. */
  npcs = new Set<string>();
  trust = new Map<string, Record<string, number>>();
  private keys = new Set<string>();
  private real = globalThis.fetch;

  install(): void {
    globalThis.fetch = (async (input: string | URL | Request, init?: RequestInit) => {
      const url = new URL(input instanceof Request ? input.url : String(input));
      if (!['economy.test', 'social.test', 'inventory.test'].includes(url.hostname)) return this.real(input, init);
      const path = url.pathname.replace('/api/internal', '');
      if (this.broken.some((p) => path.includes(p))) return Response.json({ error: 'INTERNAL_ERROR' }, { status: 500 });
      const body = init?.body ? (JSON.parse(String(init.body)) as Record<string, unknown>) : {};
      const answer = this.answer({ method: init?.method ?? 'GET', path, query: url.searchParams, body });
      if (this.lostAnswers.some((p) => path.includes(p))) throw new TypeError('fetch failed');
      return answer;
    }) as typeof fetch;
  }

  uninstall(): void {
    globalThis.fetch = this.real;
  }

  private answer({ method, path, query, body }: Call): Response {
    const [, segment, id, ...rest] = path.split('/');
    const action = rest.join('/');
    if (segment === 'pois') {
      if (method === 'GET') {
        const [offset, limit] = [Number(query.get('offset')), Number(query.get('limit'))];
        return Response.json({ items: this.pois.slice(offset, offset + limit), total: this.pois.length });
      }
      if (method === 'POST') {
        const poi = { ...body, id: crypto.randomUUID(), ownerId: (body.owner as { id: string }).id };
        this.pois.push(poi);
        return Response.json(poi, { status: 201 });
      }
      const poi = this.pois.find((p) => p.id === id);
      if (!poi) return Response.json({ error: 'NOT_FOUND' }, { status: 404 });
      if (method === 'PATCH') return Response.json(Object.assign(poi, body));
      this.pois = this.pois.filter((p) => p !== poi);
      return new Response(null, { status: 204 });
    }
    if (action === 'wallet' && method === 'GET') {
      return Response.json({ accounts: [{ currency: 'credits', balance: this.balances.get(id) ?? 0 }] });
    }
    if (action === 'wallet/debit' || action === 'wallet/credit') {
      const key = String(body.externalId);
      if (this.keys.has(key)) return Response.json({ error: 'DUPLICATE_EXTERNAL_ID' }, { status: 409 });
      const accounts = segment === 'players' ? this.balances : this.treasuries;
      const next = (accounts.get(id) ?? 0) + (action === 'wallet/debit' ? -1 : 1) * Number(body.amount);
      if (next < 0) return Response.json({ error: 'INSUFFICIENT_FUNDS' }, { status: 409 });
      this.keys.add(key);
      accounts.set(id, next);
      return Response.json({}, { status: 201 });
    }
    if (segment === 'players' && !action) return Response.json({ playerId: id, entityType: this.npcs.has(id) ? 'npc' : 'player' });
    if (action === 'corporation') return Response.json({ items: (this.belongs.get(id) ?? []).map((c) => ({ id: c })) });
    if (segment === 'politics' && !id) {
      const [offset, limit] = [Number(query.get('offset')), Number(query.get('limit'))];
      return Response.json({ items: this.powers.slice(offset, offset + limit), total: this.powers.length });
    }
    if (action === 'politics') return Response.json({ items: (this.belongs.get(id) ?? []).map((p) => ({ id: p, office: { name: this.offices.get(id) ?? 'Résident' } })) });
    if (action === 'standing' && method === 'GET') return Response.json({ standing: this.trust.get(id) ?? {} });
    if (action === 'standing' && method === 'PATCH') {
      this.standing.push({ playerId: id, domain: String(body.domain), amount: Number(body.amount) });
      return Response.json({});
    }
    if (action === 'notifications') {
      this.notifications.push({ playerId: id, type: String(body.type), data: body.data as Record<string, unknown> });
      return Response.json({ delivered: true });
    }
    return Response.json({ error: 'NOT_FOUND' }, { status: 404 });
  }
}
