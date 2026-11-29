import { expect, test } from 'claude-code/testing';
import { BridgeCallError, isUnreached, namesUnreached, retryDelay } from '../hooks/channel.ts';

test('a refused or missing socket is told from a bridge that is slow or answered', () => {
  expect(namesUnreached(new Error('connect ECONNREFUSED /home/me/.cache/cm/s-ab.sock'))).toBe(true);
  expect(namesUnreached(Object.assign(new Error('fetch failed'), { code: 'ENOENT' }))).toBe(true);
  expect(namesUnreached(new Error('connect ENOTSOCK /tmp/x'))).toBe(true);
  expect(namesUnreached(new Error('The operation timed out'))).toBe(false);
  expect(namesUnreached(new Error('socket hang up'))).toBe(false);
  expect(namesUnreached(undefined)).toBe(false);
});

test('only a call that never got to the bridge counts as unreached', () => {
  expect(isUnreached(new BridgeCallError('no bridge', true))).toBe(true);
  expect(isUnreached(new BridgeCallError('the bridge answered 503', false))).toBe(false);
  expect(isUnreached(new Error('connect ECONNREFUSED'))).toBe(false);
});

test('calls are tried again four times at 250 ms, then slower, up to every 5 s', () => {
  expect([1, 2, 3, 4, 5, 6, 7, 8, 9, 100].map(retryDelay)).toEqual([
    250, 250, 250, 250, 500, 1000, 2000, 4000, 5000, 5000,
  ]);
});
