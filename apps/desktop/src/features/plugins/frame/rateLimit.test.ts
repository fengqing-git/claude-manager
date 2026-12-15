import { expect, it } from 'vitest';
import { createRateLimit } from './rateLimit';

it('lets a number through per window, and counts only what it let through', () => {
  let now = 0;
  const limit = createRateLimit(3, 1000, () => now);
  expect([limit.take(), limit.take(), limit.take(), limit.take()]).toEqual([
    true,
    true,
    true,
    false,
  ]);
  now = 999;
  expect(limit.take()).toBe(false);
  now = 1000;
  expect(limit.take()).toBe(true);
  expect(limit.take()).toBe(true);
  expect(limit.take()).toBe(true);
  expect(limit.take()).toBe(false);
});
