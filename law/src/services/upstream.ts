/**
 * Calls to the other services (Economy, Social, Inventory) under this service's own Keycloak account.
 */
import { env } from '../config/env.js';
import { HttpError } from '../lib/httpError.js';

/** How long (ms) an upstream call may take. */
const TIMEOUT_MS = 10_000;

let token: { value: string; expiresAt: number } | null = null;

async function serviceToken(): Promise<string> {
  if (token && token.expiresAt > Date.now()) return token.value;
  const res = await fetch(env.oidc.tokenUrl, {
    method: 'POST',
    signal: AbortSignal.timeout(TIMEOUT_MS),
    body: new URLSearchParams({
      grant_type: 'client_credentials',
      client_id: env.serviceClient.id,
      client_secret: env.serviceClient.secret,
    }),
  });
  if (!res.ok) throw new HttpError(502, 'UPSTREAM_AUTH_FAILED', `Token request failed (${res.status})`);
  const json = (await res.json()) as { access_token: string; expires_in?: number };
  token = { value: json.access_token, expiresAt: Date.now() + Math.max(30, (json.expires_in ?? 60) - 30) * 1000 };
  return token.value;
}

/** An upstream refusal, with the code it answered. */
export class UpstreamError extends HttpError {
  constructor(
    public readonly upstreamStatus: number,
    public readonly upstreamCode: string | undefined,
    message: string,
  ) {
    super(502, 'UPSTREAM_FAILED', message);
  }
}

/**
 * Sends a request to an internal API and returns its JSON.
 * @throws {@link UpstreamError} on any answer but a success.
 */
export async function call<T>(service: 'economy' | 'social' | 'inventory', method: string, path: string, body?: unknown): Promise<T> {
  const target = env[service];
  if (!target.apiUrl) throw new HttpError(503, 'UPSTREAM_NOT_CONFIGURED', `${service} is not configured`);
  const auth: Record<string, string> = env.serviceClient.secret
    ? { Authorization: `Bearer ${await serviceToken()}` }
    : { 'X-Internal-Key': target.internalApiKey };
  const res = await fetch(`${target.apiUrl}/api/internal${path}`, {
    method,
    signal: AbortSignal.timeout(TIMEOUT_MS),
    headers: { 'Content-Type': 'application/json', ...auth },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await res.text();
  if (res.ok) return (text ? JSON.parse(text) : null) as T;
  let code: string | undefined;
  try {
    code = (JSON.parse(text) as { error?: string }).error;
  } catch {
    // Not one of our services' errors (a proxy page): the status is all there is.
  }
  throw new UpstreamError(res.status, code, `${service} ${method} ${path}: ${res.status} ${code ?? ''}`);
}
