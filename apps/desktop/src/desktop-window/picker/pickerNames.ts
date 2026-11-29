import type { TFunction } from 'i18next';
import { isWithin } from '@/lib/paths';
import type { Platform } from '../protocol';
import { folderName, hostAncestors, isSamePath, linuxAncestors } from './pickerPaths';
import type { Folder, Location } from './pickerState';
import type { Place, Places } from './pickerWire';

// What the picker calls folders. People never need a path of this computer: places go by their
// usual names, other folders by their own, and the way to a folder is a row of names. Linux's
// own folders are the only ones whose paths the picker shows.

export interface Crumb {
  path: string;
  label: string;
}

export function placeLabel(place: Place, platform: Platform, t: TFunction): string {
  switch (place.kind) {
    case 'home':
      return t('desktopPicker.places.home');
    case 'desktop':
      return t('desktopPicker.places.desktop');
    case 'documents':
      return t(
        platform === 'windows'
          ? 'desktopPicker.places.windows.documents'
          : 'desktopPicker.places.documents',
      );
    case 'downloads':
      return t(
        platform === 'windows'
          ? 'desktopPicker.places.windows.downloads'
          : 'desktopPicker.places.downloads',
      );
    case 'volume':
      return place.name;
  }
}

/** The name of a folder of this computer: a place's own when it is one. */
export function hostFolderLabel(
  path: string,
  places: Places,
  platform: Platform,
  t: TFunction,
): string {
  const place = places.computer.find((known) => isSamePath(known.path, path));
  if (place) return placeLabel(place, platform, t);
  if (hostAncestors(path).length > 1) return folderName(path);
  if (platform === 'macos') return t('desktopPicker.crumbs.root');
  const name = folderName(path);
  if (/^[A-Z]:$/.test(name)) return t('desktopPicker.crumbs.drive', { drive: name });
  return name || t('desktopPicker.crumbs.windows.root');
}

/**
 * Where a folder of this computer is, from the place people know it by: the home folder when it
 * is inside it, else the disk it is on.
 */
export function hostCrumbs(
  path: string,
  places: Places,
  platform: Platform,
  t: TFunction,
): Crumb[] {
  const ancestors = hostAncestors(path);
  const home = places.computer.find((place) => place.kind === 'home');
  const anchor =
    home && isWithin(path, home.path)
      ? home
      : places.computer
          .filter((place) => place.kind === 'volume' && isWithin(path, place.path))
          .sort((a, b) => b.path.length - a.path.length)[0];
  const start = anchor ? ancestors.findIndex((ancestor) => isSamePath(ancestor, anchor.path)) : 0;
  return ancestors
    .slice(Math.max(0, start))
    .map((ancestor) => ({ path: ancestor, label: hostFolderLabel(ancestor, places, platform, t) }));
}

/** Inside a shared folder: from the shared folder on, by its name. */
export function sharedCrumbs(path: string, root: string, places: Places): Crumb[] {
  const ancestors = hostAncestors(path);
  const start = ancestors.findIndex((ancestor) => isSamePath(ancestor, root));
  const shared = places.shared.find((place) => isSamePath(place.path, root));
  return ancestors.slice(Math.max(0, start)).map((ancestor, index) => ({
    path: ancestor,
    label: index === 0 && start >= 0 && shared ? shared.name : folderName(ancestor),
  }));
}

export function linuxCrumbs(path: string, linuxHome: string, t: TFunction): Crumb[] {
  const ancestors = linuxAncestors(path);
  const start = isWithin(path, linuxHome) ? ancestors.indexOf(linuxHome) : 0;
  return ancestors.slice(Math.max(0, start)).map((ancestor) => ({
    path: ancestor,
    label:
      ancestor === linuxHome
        ? t('desktopPicker.crumbs.linuxHome')
        : ancestor === '/'
          ? t('desktopPicker.crumbs.linuxRoot')
          : folderName(ancestor),
  }));
}

export function crumbsFor(
  location: Location,
  places: Places,
  platform: Platform,
  t: TFunction,
): Crumb[] {
  switch (location.section) {
    case 'linux':
      return linuxCrumbs(location.path, places.linuxHome, t);
    case 'shared':
      return location.root
        ? sharedCrumbs(location.path, location.root, places)
        : hostCrumbs(location.path, places, platform, t);
    case 'computer':
      return hostCrumbs(location.path, places, platform, t);
  }
}

/** Where a folder of this computer sits, as a short row of names: 「個人資料夾 › 專案」. */
export function hostTrail(path: string, places: Places, platform: Platform, t: TFunction): string {
  return hostCrumbs(path, places, platform, t)
    .map((crumb) => crumb.label)
    .join(' › ');
}

/**
 * Folders as the list shows them: a folder that is one of this computer's places goes by the
 * place's name (Finder's 桌面 for Desktop), and all are in the order people read their names,
 * by the language's collation with numbers by value.
 */
export function shownFolders(
  folders: Folder[],
  section: Location['section'],
  places: Places,
  platform: Platform,
  locale: string,
  t: TFunction,
): Folder[] {
  const named =
    section === 'linux'
      ? folders
      : folders.map((folder) => ({
          ...folder,
          name: hostFolderLabel(folder.path, places, platform, t),
        }));
  const collator = new Intl.Collator(locale, { numeric: true, sensitivity: 'base' });
  return named.sort((a, b) => collator.compare(a.name, b.name));
}
