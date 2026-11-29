import { describe, expect, it } from 'vitest';
import type { SharePage } from '@/ipc/types';
import {
  bytesLevel,
  displayLink,
  expiryFrom,
  formatPageBytes,
  isSoon,
  newestFirst,
  openableLink,
  pageState,
  pagesLevel,
  statusAfter,
} from './pageText';

const NOW = Date.parse('2026-11-20T02:00:00Z');
const HOUR = 3_600_000;

function page(change: Partial<SharePage> = {}): SharePage {
  return {
    id: 'p1',
    url: 'https://cmc.moe/k3v9q2m7x1ab',
    title: '報告',
    enabled: true,
    locked: false,
    status: 'active',
    expiresAt: null,
    createdAt: '2026-11-18T00:00:00Z',
    updatedAt: '2026-11-19T00:00:00Z',
    bytes: 1024,
    files: 1,
    account: 'Work',
    ...change,
  };
}

describe('share page text', () => {
  it('counts sizes the way the allowance does, so 50 MiB reads 50 MB', () => {
    expect(formatPageBytes(52_428_800, 'en-US')).toBe('50 MB');
    expect(formatPageBytes(1_874_329, 'en-US')).toBe('1.8 MB');
    expect(formatPageBytes(512, 'en-US')).toBe('512 byte');
  });

  it('shows the link without its scheme and opens only web addresses', () => {
    expect(displayLink('https://cmc.moe/k3v9q2m7x1ab')).toBe('cmc.moe/k3v9q2m7x1ab');
    expect(displayLink('http://localhost:58081/ab12cd34ef56/')).toBe(
      'localhost:58081/ab12cd34ef56',
    );
    expect(openableLink('https://cmc.moe/k3v9q2m7x1ab')).toBe('https://cmc.moe/k3v9q2m7x1ab');
    expect(openableLink('javascript:alert(1)')).toBeNull();
    expect(openableLink('file:///etc/passwd')).toBeNull();
    expect(openableLink('not a link')).toBeNull();
  });

  it('says what a visitor meets: staff first, then off, then expired', () => {
    expect(pageState(page(), NOW)).toBeNull();
    expect(pageState(page({ enabled: false, status: 'disabled' }), NOW)).toBe('disabled');
    expect(pageState(page({ locked: true, enabled: false, status: 'disabled' }), NOW)).toBe(
      'locked',
    );
    expect(pageState(page({ status: 'expired' }), NOW)).toBe('expired');
    // The clock passed the end before the server said so.
    expect(pageState(page({ expiresAt: new Date(NOW - 1000).toISOString() }), NOW)).toBe('expired');
  });

  it('works out the status a change leads to before the server answers', () => {
    expect(statusAfter({ enabled: false, expiresAt: null }, NOW)).toBe('disabled');
    expect(statusAfter({ enabled: true, expiresAt: new Date(NOW - 1).toISOString() }, NOW)).toBe(
      'expired',
    );
    expect(statusAfter({ enabled: true, expiresAt: new Date(NOW + HOUR).toISOString() }, NOW)).toBe(
      'active',
    );
  });

  it('counts expiry choices from the moment one is picked', () => {
    expect(expiryFrom('never', NOW)).toBeNull();
    expect(expiryFrom('day', NOW)).toBe(new Date(NOW + 24 * HOUR).toISOString());
    expect(expiryFrom('week', NOW)).toBe(new Date(NOW + 7 * 24 * HOUR).toISOString());
    expect(expiryFrom('month', NOW)).toBe(new Date(NOW + 30 * 24 * HOUR).toISOString());
    expect(isSoon(new Date(NOW + 5 * HOUR).toISOString(), NOW)).toBe(true);
    expect(isSoon(new Date(NOW + 3 * 24 * HOUR).toISOString(), NOW)).toBe(false);
  });

  it('turns amber near the end of the allowance and red when nothing fits', () => {
    const usage = { pages: 3, bytes: 10, quotaBytes: 100, maxPages: 100 };
    expect(bytesLevel(usage)).toBe('normal');
    expect(bytesLevel({ ...usage, bytes: 80 })).toBe('near');
    expect(bytesLevel({ ...usage, bytes: 100 })).toBe('full');
    expect(bytesLevel({ ...usage, quotaBytes: 0 })).toBe('full');
    expect(pagesLevel({ ...usage, pages: 90 })).toBe('near');
    expect(pagesLevel({ ...usage, pages: 100 })).toBe('full');
  });

  it('lists the newest change first', () => {
    const older = page({ id: 'old', updatedAt: '2026-11-01T00:00:00Z' });
    const newer = page({ id: 'new', updatedAt: '2026-11-19T00:00:00Z' });
    expect(newestFirst([older, newer]).map((entry) => entry.id)).toEqual(['new', 'old']);
  });
});
