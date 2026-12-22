import type { DiskLocations, DiskPlaceAccount, DiskPlaceView, InstanceId } from '@/ipc/types';

/** Every place, Claude Manager's own data folder first. */
export function everyPlace(places: DiskLocations | undefined): DiskPlaceView[] {
  return places ? [places.default, ...places.locations] : [];
}

/** The place an account's sandbox is in now. */
export function placeOf(
  places: DiskLocations | undefined,
  instance: InstanceId,
): DiskPlaceView | undefined {
  return everyPlace(places).find((place) =>
    place.accounts.some((account) => account.instance === instance),
  );
}

/** What an account's sandbox takes where it is, and what another disk must have free for it. */
export function accountIn(
  place: DiskPlaceView | undefined,
  instance: InstanceId,
): DiskPlaceAccount | undefined {
  return place?.accounts.find((account) => account.instance === instance);
}

/** Whether `path` is the default place, which is named rather than spelled out. */
export function isDefaultPlace(places: DiskLocations | undefined, path: string): boolean {
  return places?.default.path === path;
}
