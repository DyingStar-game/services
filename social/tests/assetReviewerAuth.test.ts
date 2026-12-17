/**
 * The guard of the asset reviews' writing: a token of the reviewers' own realm, issued to the
 * editor's client, and nothing else. Real tokens, signed by a key of the test, whose JWKS a local
 * server publishes: a player token (the players' realm), another client's, a forged or an expired
 * one are refused before the role is even looked at.
 */
import type { AddressInfo } from 'net';
import type { Server } from 'http';
import express from 'express';
import { exportJWK, generateKeyPair, SignJWT, type JWK } from 'jose';
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';

const oidc = vi.hoisted(() => ({ issuer: '', jwksUrl: '', clientId: 'dyingstar-editor' }));

vi.mock('../src/config/env.js', async (importOriginal) => {
  const original = await importOriginal<typeof import('../src/config/env.js')>();
  return {
    env: { ...original.env, authDevBypass: false, assetReviews: { ...original.env.assetReviews, oidc } },
  };
});

const { errorHandler } = await import('../src/middleware/errorHandler.js');
const { assetReviewerAuth } = await import('../src/middleware/auth.js');

const SUBJECT = '9a8b7c6d-5e4f-4a3b-b2c1-0d9e8f7a6b5c';
const PLAYERS_ISSUER = 'https://auth-preprod.dyingstar-game.com/realms/dyingstar';

let server: Server;
let baseUrl: string;
let issuer: string;
let key: CryptoKey;
let otherKey: CryptoKey;
let jwk: JWK;

async function token(claims: Record<string, unknown> = {}, options: { by?: CryptoKey; from?: string; ttl?: string } = {}) {
  return new SignJWT({ azp: 'dyingstar-editor', preferred_username: 'CornichonSubtile', realm_access: { roles: ['asset-reviewer'] }, ...claims })
    .setProtectedHeader({ alg: 'RS256', kid: 'test' })
    .setSubject(SUBJECT)
    .setIssuer(options.from ?? issuer)
    .setIssuedAt()
    .setExpirationTime(options.ttl ?? '5m')
    .sign(options.by ?? key);
}

async function call(bearer?: string): Promise<{ status: number; body: any }> {
  const res = await fetch(`${baseUrl}/write`, {
    method: 'POST',
    headers: bearer ? { authorization: `Bearer ${bearer}` } : {},
  });
  return { status: res.status, body: await res.json() };
}

beforeAll(async () => {
  // The realm's key, the only one its JWKS publishes, and a key of nobody's.
  const signer = await generateKeyPair('RS256', { extractable: true });
  key = signer.privateKey;
  otherKey = (await generateKeyPair('RS256')).privateKey;
  jwk ={ ...(await exportJWK(signer.publicKey)), kid: 'test', alg: 'RS256', use: 'sig' };

  const app = express();
  app.get('/realms/dyingstar-tools/protocol/openid-connect/certs', (_req, res) => {
    res.json({ keys: [jwk] });
  });
  app.post('/write', assetReviewerAuth, (req, res) => {
    res.json(req.player);
  });
  app.use(errorHandler);
  server = await new Promise<Server>((resolve) => {
    const listening = app.listen(0, () => resolve(listening));
  });
  baseUrl = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
  issuer = `${baseUrl}/realms/dyingstar-tools`;
});

afterAll(() => {
  server.close();
});

beforeEach(() => {
  Object.assign(oidc, { issuer, jwksUrl: '', clientId: 'dyingstar-editor' });
});

describe('assetReviewerAuth', () => {
  it("takes a token of the reviewers' realm issued to the editor, and reads the reviewer from it", async () => {
    const { status, body } = await call(await token());
    expect(status).toBe(200);
    expect(body).toEqual({ id: SUBJECT, username: 'CornichonSubtile', roles: ['asset-reviewer'] });
  });

  it("refuses a player token: another realm, even with the role", async () => {
    const { status, body } = await call(await token({}, { from: PLAYERS_ISSUER }));
    expect(status).toBe(401);
    expect(body.error).toBe('UNAUTHORIZED');
  });

  it("refuses a token of the realm issued to another client than the editor's", async () => {
    const { status, body } = await call(await token({ azp: 'dyingstar-launcher' }));
    expect(status).toBe(403);
    expect(body.error).toBe('ASSET_REVIEWS_WRONG_CLIENT');
    expect(body.message).toContain('dyingstar-launcher');
  });

  it('refuses a forged, an expired or a missing token', async () => {
    expect((await call(await token({}, { by: otherKey }))).status).toBe(401);
    expect((await call(await token({}, { ttl: '-1m' }))).status).toBe(401);
    expect((await call()).status).toBe(401);
  });

  it('says writing is off where no realm is given', async () => {
    oidc.issuer = '';
    const { status, body } = await call(await token());
    expect(status).toBe(503);
    expect(body.error).toBe('ASSET_REVIEWS_NO_ACCOUNTS');
  });
});
