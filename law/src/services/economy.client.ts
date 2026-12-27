/**
 * Economy: the money of the fines. Each movement carries a key, so asking twice moves it once.
 */
import { call, UpstreamError } from './upstream.js';

export const CURRENCY = 'credits';

interface Movement {
  amount: number;
  currency: string;
  key: string;
  reference: string;
}

/** Sends a movement; one already recorded under its key is done. */
async function once(path: string, m: Movement, type: string): Promise<void> {
  try {
    await call('economy', 'POST', path, {
      amount: m.amount,
      currency: m.currency,
      externalId: m.key,
      reference: m.reference,
      type,
    });
  } catch (err) {
    if (!(err instanceof UpstreamError && err.upstreamCode === 'DUPLICATE_EXTERNAL_ID')) throw err;
  }
}

/** Whether a debit was refused because the account does not hold enough. */
export function isInsufficientFunds(err: unknown): boolean {
  return err instanceof UpstreamError && err.upstreamCode === 'INSUFFICIENT_FUNDS';
}

export function debitPlayer(playerId: string, m: Movement): Promise<void> {
  return once(`/players/${playerId}/wallet/debit`, m, 'fee');
}

export function creditTreasury(authorityId: string, m: Movement): Promise<void> {
  return once(`/politics/${authorityId}/wallet/credit`, m, 'fee');
}

export function creditPlayer(playerId: string, m: Movement): Promise<void> {
  return once(`/players/${playerId}/wallet/credit`, m, 'fee');
}

export function debitTreasury(authorityId: string, m: Movement): Promise<void> {
  return once(`/politics/${authorityId}/wallet/debit`, m, 'fee');
}

export async function playerBalance(playerId: string, currency: string): Promise<number> {
  const { accounts } = await call<{ accounts: { currency: string; balance: number }[] }>(
    'economy',
    'GET',
    `/players/${playerId}/wallet`,
  );
  return accounts.find((a) => a.currency === currency)?.balance ?? 0;
}
