import { describe, expect, it } from 'vitest';
import {
  isLinuxPath,
  PICKER_LIMITS,
  parseBrowsed,
  parseHostListing,
  parseLinuxListing,
  parseMadeFolder,
  parsePlaces,
} from './pickerWire';

const places = {
  account: 'Work',
  start: null,
  computer: [
    { kind: 'home', name: 'ann', path: '/Users/ann' },
    { kind: 'volume', name: 'Photos', path: '/Volumes/Photos' },
  ],
  shared: [{ name: 'app', path: '/Users/ann/app', readOnly: false, available: true }],
  linuxHome: '/home/ann',
};

const listing = {
  path: '/Users/ann',
  parent: '/Users',
  sharing: 'none',
  entries: [{ name: 'app', path: '/Users/ann/app', sharing: 'shared', hidden: false }],
  truncated: false,
};

describe('the places answer', () => {
  it('reads what the shell sends', () => {
    expect(parsePlaces(places)).toEqual(places);
    expect(parsePlaces({ ...places, start: '/Users/ann/app' })?.start).toBe('/Users/ann/app');
  });

  it.each([
    [
      'a place of an unknown kind',
      { ...places, computer: [{ kind: 'trash', name: 'x', path: '/x' }] },
    ],
    ['a shared folder without its state', { ...places, shared: [{ name: 'a', path: '/a' }] }],
    ['a Linux home that is not absolute', { ...places, linuxHome: 'home/ann' }],
    ['a Linux home that climbs', { ...places, linuxHome: '/home/../etc' }],
    ['a path with a control character', { ...places, start: '/Users/a\u0000b' }],
    ['an account that is not text', { ...places, account: 3 }],
    [
      'too many places',
      { ...places, shared: Array(PICKER_LIMITS.places + 1).fill(places.shared[0]) },
    ],
  ])('refuses %s', (_, value) => {
    expect(parsePlaces(value)).toBeNull();
  });
});

describe('a listing of this computer', () => {
  it('reads the folder, its parent and its folders', () => {
    expect(parseHostListing(listing)).toEqual(listing);
    expect(parseHostListing({ ...listing, parent: null })?.parent).toBeNull();
  });

  it.each([
    ['a sharing state it does not know', { ...listing, sharing: 'maybe' }],
    [
      'an entry without hidden',
      { ...listing, entries: [{ name: 'a', path: '/a', sharing: 'none' }] },
    ],
    [
      'more folders than a listing holds',
      { ...listing, entries: Array(4097).fill(listing.entries[0]) },
    ],
    ['truncated that is not a boolean', { ...listing, truncated: 'no' }],
  ])('refuses %s', (_, value) => {
    expect(parseHostListing(value)).toBeNull();
  });
});

describe('a listing of Linux', () => {
  it('keeps the names that join as one folder and leaves out the others', () => {
    const parsed = parseLinuxListing({
      path: '/home/ann',
      parent: '/home',
      entries: ['projects', '.cache', '../etc', 'a/b', '.', '..', '', 'x\u0007'],
      truncated: false,
    });
    expect(parsed?.entries).toEqual(['projects', '.cache']);
  });

  it('refuses a folder that is not a clean absolute path', () => {
    for (const path of ['home', '/home//ann', '/home/./ann', '/home/ann/..']) {
      expect(parseLinuxListing({ path, parent: null, entries: [], truncated: false })).toBeNull();
    }
    expect(isLinuxPath('/')).toBe(true);
  });
});

describe('the smaller answers', () => {
  it('reads a made folder and the system dialog’s choice', () => {
    expect(parseMadeFolder({ path: '/Users/ann/new' })).toBe('/Users/ann/new');
    expect(parseMadeFolder({ path: '' })).toBeNull();
    expect(parseBrowsed(null)).toBeNull();
    expect(parseBrowsed('C:\\Users\\ann')).toBe('C:\\Users\\ann');
    expect(parseBrowsed(42)).toBeUndefined();
  });
});
