import { afterEach, describe, expect, it, vi } from 'vitest';
import type { DaemonClient } from '@/ipc/client';
import { PER_CONVERSATION, shortOfMemory, shortWith } from './room';

const GIB = 1024 ** 3;
const linux = (free: number) => ({ memoryTotal: 8 * GIB, memoryUsed: 8 * GIB - free });
const roomy = { memoryAvailable: 6 * GIB, memoryReserve: 2 * GIB };

afterEach(() => vi.useRealTimers());

describe('memory for one more conversation', () => {
  it('is there while the account has one conversation’s worth free', () => {
    expect(shortWith(linux(PER_CONVERSATION), roomy, 0)).toBeNull();
    expect(shortWith(linux(PER_CONVERSATION - 1), roomy, 0)).toBe('account');
  });

  it('counts what those that just started will still take', () => {
    expect(shortWith(linux(2 * PER_CONVERSATION), roomy, 2)).toBe('account');
    expect(shortWith(linux(3 * PER_CONVERSATION), roomy, 2)).toBeNull();
  });

  it('is short on a computer that is down to its reserve, whatever the account has', () => {
    expect(shortWith(linux(4 * GIB), { ...roomy, memoryAvailable: GIB }, 0)).toBe('computer');
  });

  it('is not called short when nobody could say', async () => {
    expect(shortWith(null, null, 2)).toBeNull();
    const refuses = { call: vi.fn(() => Promise.reject(new Error('stopped'))) };
    const client = refuses as unknown as Pick<DaemonClient, 'call'>;
    await expect(shortOfMemory(client, 'work', 1)).resolves.toBeNull();
  });

  it('is not waited for longer than a moment', async () => {
    vi.useFakeTimers();
    const silent = { call: () => new Promise(() => {}) } as unknown as Pick<DaemonClient, 'call'>;
    const answer = vi.fn();
    void shortOfMemory(silent, 'work', 0).then(answer);
    await vi.advanceTimersByTimeAsync(3_000);
    expect(answer).toHaveBeenCalledWith(null);
  });
});
