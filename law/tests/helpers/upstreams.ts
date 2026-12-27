/**
 * Economy and Social in memory, behind `fetch`: same keys, same refusals as the real ones.
 */
interface Call {
  method: string;
  path: string;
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
  private keys = new Set<string>();
  private real = globalThis.fetch;

  install(): void {
    globalThis.fetch = (async (input: string | URL | Request, init?: RequestInit) => {
      const url = new URL(input instanceof Request ? input.url : String(input));
      if (!['economy.test', 'social.test'].includes(url.hostname)) return this.real(input, init);
      const path = url.pathname.replace('/api/internal', '');
      if (this.broken.some((p) => path.includes(p))) return Response.json({ error: 'INTERNAL_ERROR' }, { status: 500 });
      const body = init?.body ? (JSON.parse(String(init.body)) as Record<string, unknown>) : {};
      const answer = this.answer({ method: init?.method ?? 'GET', path, body });
      if (this.lostAnswers.some((p) => path.includes(p))) throw new TypeError('fetch failed');
      return answer;
    }) as typeof fetch;
  }

  uninstall(): void {
    globalThis.fetch = this.real;
  }

  private answer({ method, path, body }: Call): Response {
    const [, segment, id, ...rest] = path.split('/');
    const action = rest.join('/');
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
