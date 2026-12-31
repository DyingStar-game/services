/**
 * Environment configuration loaded once at startup (see `.env.example`).
 */
import dotenv from 'dotenv';

dotenv.config();

/** A non-negative integer; a malformed or negative value falls back. */
function int(name: string, fallback: number): number {
  const raw = process.env[name];
  const value = raw === undefined || raw === '' ? NaN : Number(raw);
  return Number.isInteger(value) && value >= 0 ? value : fallback;
}

const issuer = process.env.OIDC_ISSUER ?? 'http://keycloak:8080/realms/dyingstar';
const nodeEnv = process.env.NODE_ENV ?? 'development';

/** One upstream service: its URL, and a dev-only shared key when there is no client secret. */
function upstream(name: 'ECONOMY' | 'SOCIAL' | 'INVENTORY') {
  return {
    apiUrl: (process.env[`${name}_API_URL`] ?? '').replace(/\/$/, ''),
    internalApiKey: process.env[`${name}_INTERNAL_API_KEY`] ?? '',
  };
}

export const env = {
  port: parseInt(process.env.PORT ?? '3000', 10),
  nodeEnv,
  corsOrigin: process.env.CORS_ORIGIN ?? 'http://localhost:5173',
  databaseUrl: process.env.DATABASE_URL ?? '',
  oidc: {
    issuer,
    jwksUrl: process.env.OIDC_JWKS_URL || `${issuer}/protocol/openid-connect/certs`,
    tokenUrl: process.env.OIDC_TOKEN_URL || `${issuer}/protocol/openid-connect/token`,
    /** Optional expected `aud` claim of player tokens; empty disables the check. */
    audience: process.env.OIDC_AUDIENCE || undefined,
    /** Expected `aud` of service-account tokens on `/api/internal/*`. */
    serviceAudience: process.env.OIDC_SERVICE_AUDIENCE || 'law-api',
  },
  /** Legacy shared secret; only honoured when `internalDevBypass` is on. */
  internalApiKey: process.env.INTERNAL_API_KEY ?? '',
  internalDevBypass: process.env.INTERNAL_DEV_BYPASS === 'true' && nodeEnv !== 'production',
  authDevBypass: process.env.AUTH_DEV_BYPASS === 'true' && nodeEnv !== 'production',
  /** Keycloak service clients (`azp`) allowed on `/api/internal/*`. */
  internal: {
    serviceClients: (process.env.INTERNAL_SERVICE_CLIENTS ?? 'svc-game,svc-universesimulator')
      .split(',')
      .map((client) => client.trim())
      .filter(Boolean),
  },
  /** This service's own Keycloak account, used to call the others. */
  serviceClient: {
    id: process.env.SERVICE_CLIENT_ID ?? 'svc-law',
    secret: process.env.SERVICE_CLIENT_SECRET ?? '',
  },
  economy: upstream('ECONOMY'),
  social: upstream('SOCIAL'),
  inventory: upstream('INVENTORY'),
  law: {
    /** How often (s) the offences that are due are settled; 0 stops it: nobody is fined. */
    settleIntervalSeconds: int('LAW_SETTLE_INTERVAL_SECONDS', 30),
    /** The most one offence may cost, whatever its law says. */
    maxFine: int('LAW_MAX_FINE', 100_000),
    /** Credits left unpaid for one point of standing lost. */
    creditsPerStandingPoint: Math.max(1, int('LAW_CREDITS_PER_STANDING_POINT', 100)),
    /** The most standing an unpaid fine may cost. */
    maxStandingPerFine: int('LAW_MAX_STANDING_PER_FINE', 100),
  },
};
