// Signing in with the game's Keycloak (the cluster client's studio): code + PKCE, a
// public client, nothing kept beyond the tab (`sessionStorage`). The access token is the
// one the API reads (`setToken`), refreshed before it expires.
//
// Seamless from the admin panel: the same realm, so a person signed in there has a Keycloak
// session. The studio first asks Keycloak without showing anything (`prompt=none`): signed in
// already, back at once with a code; otherwise Keycloak answers `login_required` and the
// studio shows its sign-in button. Tried once per tab, so it never loops.
import { setToken } from './api';
import { digest } from './sha256';

export type Oidc = { issuer: string; clientId: string };

const FLOW = 'studio.oidc.flow';
const REFRESH = 'studio.oidc.refresh';
/** The silent attempt was made in this tab (and not succeeded since). */
const SILENT = 'studio.oidc.silent';

const b64url = (bytes: ArrayBuffer | Uint8Array) =>
  btoa(String.fromCharCode(...new Uint8Array(bytes)))
    .replace(/\+/g, '-')
    .replace(/\//g, '_')
    .replace(/=+$/, '');

const random = (n = 32) => b64url(crypto.getRandomValues(new Uint8Array(n)));

/** Where Keycloak sends the browser back: this page, without its address's hash. */
const back = () => `${location.origin}${location.pathname}`;

/** Whether the silent attempt may still be made in this tab. */
export const mayTrySilently = () => !sessionStorage.getItem(SILENT);

/**
 * Off to Keycloak; back here once signed in. `silent`: Keycloak shows nothing and answers at
 * once, signed in (a code) or not (`login_required`); made once per tab.
 */
export async function signIn(o: Oidc, { silent = false }: { silent?: boolean } = {}) {
  const verifier = random(48);
  const state = random(16);
  // `crypto.subtle` only on secure pages: the cluster's studio is on http in development.
  const challenge = b64url(await digest(new TextEncoder().encode(verifier)));
  sessionStorage.setItem(FLOW, JSON.stringify({ verifier, state, hash: location.hash }));
  if (silent) sessionStorage.setItem(SILENT, '1');
  const q = new URLSearchParams({
    response_type: 'code',
    client_id: o.clientId,
    redirect_uri: back(),
    scope: 'openid',
    code_challenge: challenge,
    code_challenge_method: 'S256',
    state,
  });
  if (silent) q.set('prompt', 'none');
  location.assign(`${o.issuer}/protocol/openid-connect/auth?${q}`);
}

type Tokens = { access_token: string; refresh_token?: string; expires_in?: number };

async function token(o: Oidc, body: Record<string, string>): Promise<Tokens> {
  const r = await fetch(`${o.issuer}/protocol/openid-connect/token`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
    body: new URLSearchParams({ client_id: o.clientId, ...body }),
  });
  if (!r.ok) throw new Error(`Keycloak: ${r.status}`);
  return r.json();
}

let timer: ReturnType<typeof setTimeout> | undefined;

function keep(o: Oidc, t: Tokens) {
  setToken(t.access_token);
  if (t.refresh_token) sessionStorage.setItem(REFRESH, t.refresh_token);
  clearTimeout(timer);
  // A little before it expires, a new one.
  const ms = Math.max(10, (t.expires_in ?? 300) - 30) * 1000;
  timer = setTimeout(() => void refresh(o), ms);
}

/** A new access token from the kept refresh token; `false`: sign in again. */
export async function refresh(o: Oidc): Promise<boolean> {
  const r = sessionStorage.getItem(REFRESH);
  if (!r) return false;
  try {
    keep(o, await token(o, { grant_type: 'refresh_token', refresh_token: r }));
    return true;
  } catch {
    sessionStorage.removeItem(REFRESH);
    return false;
  }
}

/**
 * Back from Keycloak (`?code=…&state=…`, or `?error=…` when a silent attempt found no session):
 * the code for tokens, the address as it was. `true` when signed in so.
 */
export async function finishSignIn(o: Oidc): Promise<boolean> {
  const q = new URLSearchParams(location.search);
  const code = q.get('code');
  const flow = JSON.parse(sessionStorage.getItem(FLOW) ?? 'null') as { verifier: string; state: string; hash: string } | null;
  if (!flow || (!code && !q.get('error'))) return false;
  sessionStorage.removeItem(FLOW);
  history.replaceState(null, '', `${location.pathname}${flow.hash}`);
  // The router reads the address on this event only: a link received opens its page, not the first one.
  window.dispatchEvent(new HashChangeEvent('hashchange'));
  if (!code || q.get('state') !== flow.state) return false;
  keep(o, await token(o, { grant_type: 'authorization_code', code, code_verifier: flow.verifier, redirect_uri: back() }));
  // Signed in: a later expiry may try silently again.
  sessionStorage.removeItem(SILENT);
  return true;
}

/**
 * On arrival: back from Keycloak, or a reload of a tab already signed in (its refresh token).
 * `true` when the API has a token.
 */
export async function resume(o: Oidc): Promise<boolean> {
  if (await finishSignIn(o).catch(() => false)) return true;
  return refresh(o);
}

/** Signed out of the studio and of Keycloak. */
export function signOut(o: Oidc) {
  setToken(null);
  sessionStorage.removeItem(REFRESH);
  // Signed out on purpose: the button, not a silent attempt, when the page comes back.
  sessionStorage.setItem(SILENT, '1');
  clearTimeout(timer);
  const q = new URLSearchParams({ client_id: o.clientId, post_logout_redirect_uri: back() });
  location.assign(`${o.issuer}/protocol/openid-connect/logout?${q}`);
}
