import type { TFunction } from 'i18next';
import { diskName } from '@/i18n/diskText';
import type {
  DiskFolderCheck,
  DiskLocationId,
  DiskLocations,
  DiskMissing,
  DiskPlaceView,
  DiskTarget,
} from '@/ipc/types';
import { placeName } from '@/lib/diskPlaces';
import { tildePath } from '@/lib/paths';

/** Somewhere a sandbox can move to. */
export interface Destination {
  key: string;
  target: DiskTarget;
  name: string;
  /** Under the name: the folder, or for the default place the disk it is on. */
  detail: string;
  path: string;
  availableBytes?: number;
  missing?: DiskMissing;
  isDefault: boolean;
}

export const PICKED = 'picked';

/**
 * Where a sandbox that is in `current` (null: the default place) can go: the place new accounts
 * get first, then the default, then the other folders in use, last the folder just picked.
 */
export function destinations(
  places: DiskLocations,
  current: DiskLocationId | null,
  picked: { folder: string; check: DiskFolderCheck } | null,
  t: TFunction,
): Destination[] {
  const preferred = places.newAccounts ?? null;
  const from = (place: DiskPlaceView): Destination => {
    const id = place.id ?? null;
    return {
      key: id ?? 'default',
      target: id === null ? { kind: 'default' } : { kind: 'location', id },
      name:
        id === null
          ? t('disks.defaultPlace')
          : id === preferred
            ? t('disks.newAccountsPlace')
            : placeName(place.path),
      detail: id === null ? diskName(place.path, t) : tildePath(place.path),
      path: place.path,
      availableBytes: place.availableBytes,
      missing: place.missing,
      isDefault: id === null,
    };
  };
  const known = [places.default, ...places.locations]
    .filter((place) => (place.id ?? null) !== current)
    .sort((a, b) => rank(a, preferred) - rank(b, preferred))
    .map(from);
  if (!picked || known.some((place) => place.key === picked.check.existing)) return known;
  const { folder, check } = picked;
  return [
    ...known,
    {
      key: PICKED,
      target: { kind: 'folder', path: folder },
      name: placeName(check.path),
      detail: tildePath(check.path),
      path: check.path,
      availableBytes: check.availableBytes,
      isDefault: false,
    },
  ];
}

function rank(place: DiskPlaceView, preferred: DiskLocationId | null): number {
  if ((place.id ?? null) === preferred) return 0;
  return place.id === undefined ? 1 : 2;
}
