/** At most `limit` takes within any `windowMs`; a refused take doesn't count. */
export function createRateLimit(
  limit: number,
  windowMs: number,
  now: () => number = () => performance.now(),
) {
  const times: number[] = [];
  return {
    take(): boolean {
      const at = now();
      while (times.length > 0 && at - (times[0] ?? at) >= windowMs) times.shift();
      if (times.length >= limit) return false;
      times.push(at);
      return true;
    },
  };
}

export type RateLimit = ReturnType<typeof createRateLimit>;
