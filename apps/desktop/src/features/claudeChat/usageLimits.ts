import type { TFunction } from 'i18next';
import type { ChatContext } from './chatModel';
import type { ChatUsage, RateLimit } from './protocol';

const MINUTE_MS = 60_000;

/** A limit whose reset has passed is no longer reached, whatever its last reading said. */
export function limitReached(limit: RateLimit, now = Date.now()): boolean {
  if (limit.resetsAt && new Date(limit.resetsAt).getTime() <= now) return false;
  return limit.percentUsed >= 100;
}

export function usageAtLimit(usage: ChatUsage | null, now = Date.now()): boolean {
  return usage?.rateLimits.some((limit) => limitReached(limit, now)) === true;
}

export interface ContextFigures {
  tokens: number | null;
  window: number | null;
  percent: number | null;
}

/** One answer to how full the context is: the fuller count while it is good, else the last reading. */
export function contextFigures(
  usage: ChatUsage | null,
  context: ChatContext | null,
): ContextFigures {
  if (context) return { tokens: context.total, window: context.max, percent: context.percent };
  return {
    tokens: usage?.contextTokens ?? null,
    window: usage?.contextWindow ?? null,
    percent: usage?.contextPercent ?? null,
  };
}

export function resetCountdown(at: string, now: number, t: TFunction): string | null {
  const minutes = Math.ceil((new Date(at).getTime() - now) / MINUTE_MS);
  if (Number.isNaN(minutes) || minutes <= 0) return null;
  const days = Math.floor(minutes / (24 * 60));
  const hours = Math.floor((minutes % (24 * 60)) / 60);
  if (days > 0) return t('chat.usage.inDays', { days, hours });
  if (hours > 0) return t('chat.usage.inHours', { hours, minutes: minutes % 60 });
  return t('chat.usage.inMinutes', { minutes });
}
