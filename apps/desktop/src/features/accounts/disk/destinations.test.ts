import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type { DiskLocations, DiskMissing } from '@/ipc/types';
import { T7_CHECK } from '@/test/disks';
import { destinations, PICKED } from './destinations';

const DEFAULT = '/Users/me/Library/Application Support/dev.zoe.claude-manager/vm';
const missing: DiskMissing = {
  path: '/Volumes/Old/Claude Manager Linux',
  cause: 'notConnected',
  since: '2026-01-02T03:04:05Z',
};

function places(newAccounts?: string): DiskLocations {
  return {
    default: { path: DEFAULT, availableBytes: 9, accounts: [] },
    locations: [
      { id: 'old', path: missing.path, accounts: [], missing },
      { id: 't7', path: '/Volumes/T7/Claude Manager Linux', availableBytes: 5, accounts: [] },
    ],
    newAccounts,
  };
}

const keys = (...args: Parameters<typeof destinations>) => destinations(...args).map((d) => d.key);

describe('where a sandbox can go', () => {
  it('puts the place new accounts get first, then the default, then the rest', () => {
    expect(keys(places('t7'), 'old', null, i18n.t)).toEqual(['t7', 'default']);
    expect(keys(places(), 't7', null, i18n.t)).toEqual(['default', 'old']);
    expect(keys(places('t7'), null, null, i18n.t)).toEqual(['t7', 'old']);
  });

  it('never offers the place the sandbox is in', () => {
    expect(keys(places('t7'), 't7', null, i18n.t)).not.toContain('t7');
    expect(keys(places(), null, null, i18n.t)).not.toContain('default');
  });

  it('keeps a place that is not connected, saying so', () => {
    const [, old] = destinations(places('t7'), null, null, i18n.t);
    expect(old).toMatchObject({ key: 'old', missing });
  });

  it('names a place by its disk, and the default one by its name', async () => {
    await i18n.changeLanguage('zh-TW');
    const [first, , third] = destinations(places(), 'nowhere', null, i18n.t);
    expect(first).toMatchObject({ name: '預設位置', detail: '這台 Mac', isDefault: true });
    expect(third).toMatchObject({
      name: 'T7',
      detail: '/Volumes/T7/Claude Manager Linux',
      target: { kind: 'location', id: 't7' },
    });
  });

  it('adds the folder just picked, by the folder the person chose', () => {
    const picked = {
      folder: '/Volumes/New',
      check: { ...T7_CHECK, path: '/Volumes/New/Claude Manager Linux' },
    };
    const last = destinations(places(), null, picked, i18n.t).at(-1);
    expect(last).toMatchObject({
      key: PICKED,
      target: { kind: 'folder', path: '/Volumes/New' },
      path: '/Volumes/New/Claude Manager Linux',
    });
  });

  it('does not list a picked folder twice when it is one of the places already', () => {
    const picked = { folder: '/Volumes/T7', check: { ...T7_CHECK, existing: 't7' } };
    expect(keys(places(), null, picked, i18n.t)).toEqual(['old', 't7']);
  });
});
