import { describe, expect, it } from 'vitest';
import { hostAncestors, isSamePath, joinLinux } from './pickerPaths';
import {
  answerFor,
  answerReplacing,
  answerWithOuter,
  chosenFolders,
  fromLinuxListing,
  initialState,
  type Listing,
  type Location,
  needsSharing,
  type PickerState,
  parentLocation,
  pickerReducer,
  startLocation,
} from './pickerState';
import type { Places } from './pickerWire';

const home: Location = { section: 'computer', path: '/Users/ann', root: null };

const listing: Listing = {
  path: '/Users/ann',
  parent: '/Users',
  sharing: 'none',
  folders: [
    { name: 'app', path: '/Users/ann/app', sharing: 'shared', hidden: false },
    { name: 'notes', path: '/Users/ann/notes', sharing: 'none', hidden: false },
    { name: '.ssh', path: '/Users/ann/.ssh', sharing: 'none', hidden: true },
  ],
  truncated: false,
};

const places: Places = {
  account: 'Work',
  start: null,
  computer: [
    { kind: 'home', name: 'ann', path: '/Users/ann' },
    { kind: 'desktop', name: 'Desktop', path: '/Users/ann/Desktop' },
  ],
  shared: [{ name: 'app', path: '/Users/ann/app', readOnly: false, available: true }],
  linuxHome: '/home/ann',
};

function listed(state: PickerState = initialState, select?: string[]): PickerState {
  const going = pickerReducer(state, {
    type: 'go',
    visit: state.visit + 1,
    location: home,
    select,
  });
  return pickerReducer(going, { type: 'listed', visit: going.visit, listing });
}

describe('visiting folders', () => {
  it('drops a listing for a folder the person already left', () => {
    const first = pickerReducer(initialState, { type: 'go', visit: 1, location: home });
    const second = pickerReducer(first, {
      type: 'go',
      visit: 2,
      location: { ...home, path: '/Users/ann/app' },
    });
    const late = pickerReducer(second, { type: 'listed', visit: 1, listing });
    expect(late).toBe(second);
    expect(late.status).toBe('loading');
  });

  it('keeps a wanted selection only when the folder lists it, as the listing spells it', () => {
    const state = listed(initialState, ['/Users/ann/app', '/Users/ann/gone']);
    expect(state.selected).toEqual(['/Users/ann/app']);
    expect(state.status).toBe('ready');
  });

  it('shows hidden folders when the folder picked elsewhere is one', () => {
    expect(listed(initialState, ['/Users/ann/.ssh']).showHidden).toBe(true);
  });

  it('lets go of hidden selected folders when hidden folders are hidden again', () => {
    const state = pickerReducer(listed(initialState, ['/Users/ann/.ssh', '/Users/ann/app']), {
      type: 'showHidden',
      show: false,
    });
    expect(state.selected).toEqual(['/Users/ann/app']);
  });

  it('records why a folder could not be listed, for this visit only', () => {
    const going = pickerReducer(initialState, { type: 'go', visit: 1, location: home });
    const error = { code: 'folder_access_denied' as const, message: 'no' };
    expect(pickerReducer(going, { type: 'failed', visit: 0, error })).toBe(going);
    expect(pickerReducer(going, { type: 'failed', visit: 1, error })).toMatchObject({
      status: 'failed',
      error,
    });
  });
});

describe('what the picker chooses', () => {
  it('chooses the folder shown when nothing is selected, as the open panel does', () => {
    const chosen = chosenFolders(listed(), '個人資料夾');
    expect(chosen).toEqual([
      { name: '個人資料夾', path: '/Users/ann', sharing: 'none', hidden: false },
    ]);
    expect(needsSharing(home, chosen)).toBe(true);
    expect(answerFor(home, chosen)).toEqual({ kind: 'host', paths: ['/Users/ann'], share: true });
  });

  it('chooses the selected folders, in the list’s order', () => {
    const state = pickerReducer(listed(), {
      type: 'select',
      paths: ['/Users/ann/notes', '/Users/ann/app'],
    });
    const chosen = chosenFolders(state, 'ann');
    expect(chosen.map((folder) => folder.name)).toEqual(['app', 'notes']);
    expect(needsSharing(home, chosen.slice(0, 1))).toBe(false);
  });

  it('answers Linux folders as Linux paths, never sharing them', () => {
    const linux: Location = { section: 'linux', path: '/home/ann', root: null };
    const folders = fromLinuxListing({
      path: '/home/ann',
      parent: '/home',
      entries: ['projects', '.cache'],
      truncated: false,
    }).folders;
    expect(folders.map((folder) => [folder.path, folder.hidden])).toEqual([
      ['/home/ann/projects', false],
      ['/home/ann/.cache', true],
    ]);
    expect(needsSharing(linux, folders)).toBe(false);
    expect(answerFor(linux, folders.slice(0, 1))).toEqual({
      kind: 'linux',
      paths: ['/home/ann/projects'],
    });
  });

  it('asks again with the shared folder around the chosen one, once', () => {
    const answer = { kind: 'host' as const, paths: ['/team/week', '/notes', '/team'], share: true };
    expect(answerWithOuter(answer, '/team/week', '/team')).toEqual({
      kind: 'host',
      paths: ['/team', '/notes'],
      share: true,
    });
    expect(answerReplacing(answer)).toMatchObject({ replace: true });
  });
});

describe('going up', () => {
  it('follows the listing, and the path while there is none', () => {
    expect(parentLocation(home, listing)?.path).toBe('/Users');
    expect(parentLocation(home, { ...listing, parent: null })).toBeNull();
    expect(parentLocation({ ...home, path: '/Users/ann/locked' }, null)?.path).toBe('/Users/ann');
    expect(parentLocation({ section: 'linux', path: '/', root: null }, null)).toBeNull();
  });

  it('never climbs out of a shared folder from 共用資料夾', () => {
    const shared: Location = { section: 'shared', path: '/Users/ann/app', root: '/Users/ann/app' };
    expect(parentLocation(shared, { ...listing, path: '/Users/ann/app' })).toBeNull();
    const inside = { ...shared, path: '/Users/ann/app/src' };
    expect(parentLocation(inside, { ...listing, parent: '/Users/ann/app' })?.path).toBe(
      '/Users/ann/app',
    );
  });
});

describe('where the picker opens', () => {
  it('opens at Claude’s suggestion, else at home, else what there is', () => {
    expect(startLocation({ ...places, start: '/Users/ann/app' }).path).toBe('/Users/ann/app');
    expect(startLocation(places)).toEqual(home);
    expect(startLocation({ ...places, computer: [] })).toEqual({
      section: 'shared',
      path: '/Users/ann/app',
      root: '/Users/ann/app',
    });
    expect(startLocation({ ...places, computer: [], shared: [] })).toEqual({
      section: 'linux',
      path: '/home/ann',
      root: null,
    });
  });
});

describe('paths', () => {
  it('lists the folders above a path, the disk first', () => {
    expect(hostAncestors('/Users/ann/app')).toEqual([
      '/',
      '/Users',
      '/Users/ann',
      '/Users/ann/app',
    ]);
    expect(hostAncestors('C:\\Users\\ann')).toEqual(['C:\\', 'C:\\Users', 'C:\\Users\\ann']);
    expect(hostAncestors('D:\\')).toEqual(['D:\\']);
    expect(hostAncestors('\\\\?\\C:\\Users')).toEqual(['C:\\', 'C:\\Users']);
    expect(hostAncestors('\\\\server\\share\\docs')).toEqual([
      '\\\\server\\share',
      '\\\\server\\share\\docs',
    ]);
  });

  it('compares Windows paths without case, and joins Linux names', () => {
    expect(isSamePath('C:\\Users\\Ann', 'c:\\users\\ann')).toBe(true);
    expect(isSamePath('/Users/Ann', '/Users/ann')).toBe(false);
    expect(joinLinux('/', 'home')).toBe('/home');
    expect(joinLinux('/home', 'ann')).toBe('/home/ann');
  });
});
