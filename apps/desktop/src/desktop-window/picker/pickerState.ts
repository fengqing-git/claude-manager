import type { ApiError } from '@/ipc/types';
import { isWithin } from '@/lib/paths';
import { hostAncestors, isSamePath, joinLinux, linuxAncestors } from './pickerPaths';
import {
  type HostListing,
  type LinuxListing,
  PICKER_LIMITS,
  type PickerAnswer,
  type Places,
  type Sharing,
} from './pickerWire';

/** The sidebar's three places. */
export type Section = 'computer' | 'shared' | 'linux';

/** A folder the picker shows, in the sidebar place it was reached from. */
export interface Location {
  section: Section;
  path: string;
  /** In 共用資料夾: the shared folder it is in, which the picker does not climb out of. */
  root: string | null;
}

export interface Folder {
  name: string;
  path: string;
  /** Whether the account sees it; Linux's own folders have no such question. */
  sharing: Sharing | null;
  hidden: boolean;
}

export interface Listing {
  path: string;
  parent: string | null;
  sharing: Sharing | null;
  folders: Folder[];
  truncated: boolean;
}

export interface PickerState {
  location: Location | null;
  /** The folders in `location`, once listed. */
  listing: Listing | null;
  status: 'loading' | 'ready' | 'failed';
  error: ApiError | null;
  /** Paths of the selected folders inside the one shown, in the order they were chosen. */
  selected: string[];
  showHidden: boolean;
  /** Counts visits; a listing for an earlier one is dropped. */
  visit: number;
}

export type PickerAction =
  | { type: 'go'; visit: number; location: Location; select?: string[] }
  | { type: 'listed'; visit: number; listing: Listing }
  | { type: 'failed'; visit: number; error: ApiError }
  | { type: 'select'; paths: string[] }
  | { type: 'showHidden'; show: boolean };

export const initialState: PickerState = {
  location: null,
  listing: null,
  status: 'loading',
  error: null,
  selected: [],
  showHidden: false,
  visit: 0,
};

export function pickerReducer(state: PickerState, action: PickerAction): PickerState {
  switch (action.type) {
    case 'go':
      return {
        ...state,
        location: action.location,
        listing: null,
        status: 'loading',
        error: null,
        selected: action.select ?? [],
        visit: action.visit,
      };
    case 'listed': {
      if (action.visit !== state.visit || !state.location) return state;
      const { listing } = action;
      // Selected as the folder lists it, however it was spelled when asked for.
      const wantedFolders = listing.folders.filter((folder) =>
        state.selected.some((path) => isSamePath(path, folder.path)),
      );
      const wanted = wantedFolders.map((folder) => folder.path);
      // A folder picked elsewhere may be a hidden one: show hidden folders then.
      const isHiddenWanted = wantedFolders.some((folder) => folder.hidden);
      return {
        ...state,
        location: { ...state.location, path: listing.path },
        listing,
        status: 'ready',
        selected: wanted,
        showHidden: state.showHidden || isHiddenWanted,
      };
    }
    case 'failed':
      if (action.visit !== state.visit) return state;
      return { ...state, status: 'failed', error: action.error, selected: [] };
    case 'select':
      return { ...state, selected: action.paths };
    case 'showHidden': {
      const listing = state.listing;
      const selected =
        action.show || !listing
          ? state.selected
          : state.selected.filter(
              (path) => !listing.folders.find((folder) => folder.path === path)?.hidden,
            );
      return { ...state, showHidden: action.show, selected };
    }
  }
}

export function fromHostListing(listing: HostListing): Listing {
  return {
    path: listing.path,
    parent: listing.parent,
    sharing: listing.sharing,
    folders: listing.entries.map(({ name, path, sharing, hidden }) => ({
      name,
      path,
      sharing,
      hidden,
    })),
    truncated: listing.truncated,
  };
}

export function fromLinuxListing(listing: LinuxListing): Listing {
  return {
    path: listing.path,
    parent: listing.parent,
    sharing: null,
    folders: listing.entries.map((name) => ({
      name,
      path: joinLinux(listing.path, name),
      sharing: null,
      hidden: name.startsWith('.'),
    })),
    truncated: listing.truncated,
  };
}

export function visibleFolders(listing: Listing, showHidden: boolean): Folder[] {
  return showHidden ? listing.folders : listing.folders.filter((folder) => !folder.hidden);
}

/** Where the picker opens: Claude's suggestion, else the home folder, else what there is. */
export function startLocation(places: Places): Location {
  if (places.start) return { section: 'computer', path: places.start, root: null };
  const home = places.computer.find((place) => place.kind === 'home') ?? places.computer[0];
  if (home) return { section: 'computer', path: home.path, root: null };
  const shared = places.shared.find((place) => place.available);
  if (shared) return { section: 'shared', path: shared.path, root: shared.path };
  return { section: 'linux', path: places.linuxHome, root: null };
}

/**
 * The folder one level up, when the place allows it: as the listing says, or from the path
 * while there is no listing (the folder could not be read), so the way back is never closed.
 */
export function parentLocation(location: Location, listing: Listing | null): Location | null {
  const ancestors =
    location.section === 'linux' ? linuxAncestors(location.path) : hostAncestors(location.path);
  const parent = listing ? listing.parent : (ancestors.at(-2) ?? null);
  if (parent === null) return null;
  if (location.section === 'shared') {
    if (!location.root || isSamePath(location.path, location.root)) return null;
    if (!isWithin(parent, location.root)) return null;
  }
  return { ...location, path: parent };
}

/**
 * What the accept button chooses: the selected folders, in the list's order, or else the
 * folder shown, as in the system's own open panel.
 */
export function chosenFolders(state: PickerState, currentName: string): Folder[] {
  const { listing } = state;
  if (!listing) return [];
  const selected = new Set(state.selected);
  const folders = visibleFolders(listing, state.showHidden).filter((folder) =>
    selected.has(folder.path),
  );
  if (folders.length > 0) return folders;
  return [{ name: currentName, path: listing.path, sharing: listing.sharing, hidden: false }];
}

/** Whether choosing these folders shares them with the account first. */
export function needsSharing(location: Location, chosen: Folder[]): boolean {
  return location.section !== 'linux' && chosen.some((folder) => folder.sharing === 'none');
}

export function isTooMany(chosen: Folder[]): boolean {
  return chosen.length > PICKER_LIMITS.chosen;
}

/** The answer for the shell: this computer's folders are always shared as they are chosen. */
export function answerFor(location: Location, chosen: Folder[]): PickerAnswer {
  const paths = chosen.map((folder) => folder.path);
  return location.section === 'linux'
    ? { kind: 'linux', paths }
    : { kind: 'host', paths, share: true };
}

/** The same answer with `inner` swapped for the shared folder around it. */
export function answerWithOuter(answer: PickerAnswer, inner: string, outer: string): PickerAnswer {
  if (answer.kind !== 'host') return answer;
  const paths: string[] = [];
  for (const path of answer.paths) {
    const next = isSamePath(path, inner) ? outer : path;
    if (!paths.some((known) => isSamePath(known, next))) paths.push(next);
  }
  return { ...answer, paths };
}

/** The same answer, allowed to replace the shared folders inside the chosen ones. */
export function answerReplacing(answer: PickerAnswer): PickerAnswer {
  return answer.kind === 'host' ? { ...answer, replace: true } : answer;
}
