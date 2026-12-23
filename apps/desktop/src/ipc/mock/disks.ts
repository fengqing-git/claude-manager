import { diskOf, shareMacDisk } from '@/lib/diskPlaces';
import { baseName, isWithin } from '@/lib/paths';
import { isWindows } from '@/lib/platform';
import { apiError, DaemonError } from '../errors';
import type { MethodName } from '../methods';
import {
  type ApiError,
  type CheckDiskFolder,
  COLORS,
  type DiskFolderCheck,
  type DiskLocationId,
  type DiskLocations,
  type DiskMissing,
  type DiskMissingCause,
  type DiskMoveOutcome,
  type DiskMoveStage,
  type DiskPlaceAccount,
  type DiskTarget,
  type InstanceStatus,
  type InstanceTarget,
  type MoveDisk,
  type Notice,
  type OldDisk,
  type OsError,
  type RelocateDisks,
  type SetDefaultDiskLocation,
} from '../types';
import { ids, type MockInstance } from './fixtures';
import type { Lifecycle } from './lifecycle';
import type { MockRuntime } from './runtime';

const GB = 1_000_000_000;
/** Free space a disk must have besides the copy itself (`DISK_SPARE_BYTES` in the daemon). */
const SPARE = 1024 ** 3;
/** The daemon reports at most four times a second. */
const TICK = 250;
/** How long calling a move off takes, live: the half-made copy is deleted first. */
const CANCELLING = 600;
/** How long the late stage of `moving-late` stays on screen, live. */
const LINGERS = 60_000;
/** Long enough for the app to be on screen when a scene opens with a notice. */
const NOTICE_AFTER = 1_500;
/** A missing place is found again at this look, so both answers of a recheck can be tried. */
const LOOKS_UNTIL_BACK = 2;

const STAGES: readonly DiskMoveStage[] = [
  'preparing',
  'copying',
  'verifying',
  'switching',
  'confirming',
  'removingOld',
];
/** How long each stage takes, live. */
const SECONDS: Readonly<Record<DiskMoveStage, number>> = {
  waiting: 1,
  preparing: 1,
  copying: 14,
  verifying: 7,
  switching: 1,
  confirming: 2,
  removingOld: 1,
};
/** `DiskMoveStage::is_cancellable` in cm-proto. */
const CANCELLABLE: ReadonlySet<DiskMoveStage> = new Set<DiskMoveStage>([
  'waiting',
  'preparing',
  'copying',
  'verifying',
]);

/** The folder Claude Manager makes in the one the person chose: the place itself. */
export const PLACE_FOLDER = 'Claude Manager Linux';
/** The external disk of most scenes; `D:` in the Windows interface. */
export const T7 = '/Volumes/T7';
export const T7_PLACE = `${T7}/${PLACE_FOLDER}`;

function locationId(count: number): DiskLocationId {
  return `0192f7a0-00d1-7000-8000-${String(count).padStart(12, '0')}`;
}

/** The id of the first place outside the data folder: T7 in every scene that has one. */
export const T7_LOCATION = locationId(1);

/** What the folder picker of a scene answers. */
const MAC_FOLDERS = {
  external: T7,
  /** The same disk, back under another name. */
  renamed: `${T7} 1`,
  /** Its folder, put somewhere else on the disk. */
  putElsewhere: `${T7}/Sandboxes`,
  unencrypted: '/Volumes/Archive',
  otherUsers: '/Volumes/Shared',
  refused: '/Volumes/',
  long: '/Volumes/Portable SSD of the Whole Studio with Every Project since 2019/Sandboxes and Other Large Files Nobody Should Delete/2026',
};
const WINDOWS_FOLDERS: typeof MAC_FOLDERS = {
  external: 'D:\\',
  renamed: 'G:\\',
  putElsewhere: 'D:\\Sandboxes',
  unencrypted: 'F:\\',
  otherUsers: 'E:\\',
  refused: 'F:\\',
  long: 'D:\\Portable SSD of the Whole Studio with Every Project since 2019\\Sandboxes and Other Large Files Nobody Should Delete\\2026',
};

function folders(): typeof MAC_FOLDERS {
  return isWindows() ? WINDOWS_FOLDERS : MAC_FOLDERS;
}

/** Every reason a folder can be refused for: `refuse-<reason>` on any disk is. */
export const DISK_REFUSALS = [
  'not_enough_space',
  'file_system',
  'network',
  'own_folder',
  'shared',
  'taken',
  'unsafe_parent',
  'unsafe_drive',
  'drive_alias',
  'unsupported_drive',
  'drives_hidden',
  'removable',
  'not_writable',
  'read_only',
  'cloud',
  'efs_encrypted',
  'link',
  'unsupported_characters',
  'missing',
  'disk_missing',
  'locked',
  'not_a_folder',
  'path_too_long',
  'not_local_path',
  'unusable_name',
  'refused',
  'no_permission',
  'unreadable',
] as const;
export type MockDiskRefusal = (typeof DISK_REFUSALS)[number];

/** What the daemon says besides the reason, for the reasons that need more. */
const REFUSAL_PARAMS: Readonly<Record<string, Record<string, string>>> = {
  not_enough_space: { needed: '23400000000', available: '6000000000' },
  file_system: { file_system: 'ExFAT' },
  shared: { account: 'Work' },
  unreadable: { code: 'EIO' },
};

/**
 * Where accounts' sandboxes are, and how moving them goes, in the mock. `?disks=<scene>` picks
 * one for the browser preview, `scenarios.disks` at any time; `refuse:<reason>` has the folder
 * picker answer a folder that is refused for that reason.
 */
export const DISK_SCENES = [
  'external',
  'moving',
  'moving-late',
  'queue',
  'missing',
  'folder-missing',
  'refused',
  'no-permission',
  'unreadable',
  'start-failed',
  'not-checked',
  'mismatch',
  'target-lost',
  'target-full',
  'copy-error',
  'old-left',
  'old-waits',
  'old-theirs',
  'leftover',
  'unfinished',
  'unencrypted',
  'other-users',
  'long',
  'many',
] as const;
export type MockDiskScene = (typeof DISK_SCENES)[number] | `refuse:${MockDiskRefusal}`;

export function disksFromUrl(): MockDiskScene | null {
  if (typeof window === 'undefined') return null;
  const value = new URLSearchParams(window.location.search).get('disks');
  const refusal = DISK_REFUSALS.find((reason) => value === `refuse:${reason}`);
  if (refusal) return `refuse:${refusal}`;
  return DISK_SCENES.find((scene) => scene === value) ?? null;
}

/** How the next move ends, when not well. */
type PlannedEnd = Extract<
  MockDiskScene,
  'start-failed' | 'not-checked' | 'mismatch' | 'target-lost' | 'target-full' | 'copy-error'
>;

/** Where a move breaks off, for the ends that leave the sandbox where it was. */
const BREAKS: Readonly<
  Partial<
    Record<PlannedEnd, { stage: DiskMoveStage; share: number; reason: string; detail?: string }>
  >
> = {
  'copy-error': {
    stage: 'copying',
    share: 0.35,
    reason: 'copy',
    detail: 'reading at 4295229440: Input/output error (os error 5)',
  },
  'target-lost': { stage: 'copying', share: 0.6, reason: 'target_lost' },
  'target-full': { stage: 'copying', share: 0.85, reason: 'target_full' },
  mismatch: { stage: 'verifying', share: 1, reason: 'mismatch' },
};

/** The accounts `many` adds to the four samples. */
const CROWD = ['Client B', 'Client C', 'Design', 'Marketing', 'Blog', 'Data', 'Ops', 'Archive'];

interface Volume {
  availableBytes: number;
  fileSystem: string;
  isExternal: boolean;
  isEncrypted: boolean;
  hasOtherUsers?: boolean;
}

/** The disk a path is on. The computer's own is the one the data folder is on. */
function volumeOf(path: string): Volume {
  const disk = diskOf(path);
  const fileSystem = isWindows() ? 'NTFS' : 'APFS';
  if (disk === null || disk === 'C:') {
    return { availableBytes: 312 * GB, fileSystem, isExternal: false, isEncrypted: true };
  }
  const { unencrypted, otherUsers } = folders();
  const external = { fileSystem, isExternal: true };
  if (disk === diskOf(unencrypted)) {
    return { ...external, availableBytes: 1_200 * GB, isEncrypted: false };
  }
  if (disk === diskOf(otherUsers)) {
    return { ...external, availableBytes: 860 * GB, isEncrypted: true, hasOtherUsers: true };
  }
  return { ...external, availableBytes: 410 * GB, isEncrypted: true };
}

function isSamePath(a: string, b: string): boolean {
  return isWithin(a, b) && isWithin(b, a);
}

/** The place in a folder; choosing the place itself means the same one. */
function placeIn(folder: string): string {
  const separator = /^[A-Za-z]:/.test(folder) ? '\\' : '/';
  const trimmed = folder.replace(/[\\/]+$/, '');
  if (baseName(trimmed) === PLACE_FOLDER) return trimmed;
  return `${trimmed}${separator}${PLACE_FOLDER}`;
}

function unusable(path: string, reason: string, params: Record<string, string> = {}): ApiError {
  return apiError('disk_location_unusable', `sandboxes can't go in ${path}: ${reason}`, {
    path,
    reason,
    ...params,
  });
}

function moveInProgress(entry: MockInstance): ApiError {
  return apiError('disk_move_in_progress', 'the sandbox is moving to another place', {
    account: entry.instance.name,
  });
}

function missingError(account: string, { path, cause }: DiskMissing): ApiError {
  const reason = cause.replace(/[A-Z]/g, (letter) => `_${letter.toLowerCase()}`);
  return apiError('disk_missing', `${path} can't be reached: ${reason}`, { account, path, reason });
}

/** What the system said of a place that is there but can't be opened. */
function osErrorOf(cause: DiskMissingCause): OsError | undefined {
  if (cause === 'notConnected' || cause === 'folderMissing') return undefined;
  if (isWindows()) {
    return cause === 'unreadable'
      ? { code: 'ERROR_IO_DEVICE', message: 'I/O device error (os error 1117)' }
      : { code: 'ERROR_ACCESS_DENIED', message: 'Access is denied. (os error 5)' };
  }
  if (cause === 'refused') {
    return { code: 'EPERM', message: 'Operation not permitted (os error 1)' };
  }
  if (cause === 'noPermission') {
    return { code: 'EACCES', message: 'Permission denied (os error 13)' };
  }
  return { code: 'EIO', message: 'Input/output error (os error 5)' };
}

interface Place {
  id: DiskLocationId;
  path: string;
  missing?: DiskMissing;
  /** Times someone looked for it while it was missing. */
  looks: number;
  /** What accounts deleted while it was missing left there. */
  leftovers: { name: string; bytes: number }[];
}

interface Move {
  entry: MockInstance;
  from: string;
  to: string;
  stages: DiskMoveStage[];
  /** Which of `stages` it is in. */
  at: number;
  /** Milliseconds of that stage gone by. */
  spent: number;
  end: PlannedEnd | null;
  stop: () => void;
}

function stageOf(move: Move): DiskMoveStage {
  return move.stages[move.at] ?? 'waiting';
}

/** A place outside the data folder, as `system.doctor` looks at it. */
export interface MockPlaceHealth {
  path: string;
  availableBytes: number;
  isEncrypted: boolean;
  missing?: DiskMissing;
  accounts: string[];
  hasLeftovers: boolean;
}

const mocks = new WeakMap<MockRuntime, MockDisks>();

export function disksOf(runtime: MockRuntime): MockDisks {
  let disks = mocks.get(runtime);
  if (!disks) {
    disks = new MockDisks(runtime);
    mocks.set(runtime, disks);
  }
  return disks;
}

/**
 * The places accounts' sandboxes are in and their moves, one at a time and stage by stage as the
 * daemon goes, without writing anything. Without background activity (tests), every stage ends at
 * once, except where a scene holds one still.
 */
export class MockDisks {
  private places: Place[] = [];
  private moves: Move[] = [];
  private planned: PlannedEnd | null = null;
  /** The stage a scene holds still while there is no background activity. */
  private held: DiskMoveStage | null = null;
  private picked: string | null = null;
  private registered = 0;
  /** Accounts a scene added. */
  private crowd: string[] = [];
  /** Counts the scenes, so what an earlier one still had to say is dropped. */
  private round = 0;

  constructor(private readonly runtime: MockRuntime) {
    // The bytes of a move go out as events only: whoever connects later hears where it stands.
    runtime.onConnectionChange((state) => {
      if (state !== 'connected') return;
      runtime.schedule(0, () => {
        for (const move of this.moves) this.report(move);
      });
    });
    // Once an account has started from where its sandbox is now, the old copy goes by itself,
    // unless another computer has used it.
    runtime.subscribe((event) => {
      if (event.event !== 'instance.status') return;
      const { instance, status } = event.data;
      if (status.state.kind !== 'running' || !status.oldDisk) return;
      runtime.schedule(runtime.options.live ? 1_500 : 0, () => {
        const entry = this.entry(instance);
        if (!entry?.status.oldDisk || entry.status.oldDisk.isUsedElsewhere) return;
        runtime.setStatus(entry, { oldDisk: undefined });
      });
    });
  }

  handlers(): Partial<Record<MethodName, (params: never) => unknown>> {
    return {
      'instance.moveDisk': (params: MoveDisk) => this.move(params),
      'instance.moveDisk.cancel': (params: InstanceTarget) => this.cancel(params),
      'instance.moveDisk.back': (params: InstanceTarget) => this.back(params),
      'instance.moveDisk.removeOld': (params: InstanceTarget) => this.removeOld(params),
      'instance.moveDisk.keepOld': (params: InstanceTarget) => this.keepOld(params),
      'diskLocation.list': () => this.list(),
      'diskLocation.check': ({ path }: CheckDiskFolder) => this.check(path),
      'diskLocation.recheck': () => this.recheck(),
      'diskLocation.setDefault': (params: SetDefaultDiskLocation) => this.setDefault(params),
      'diskLocation.relocate': (params: RelocateDisks) => this.relocate(params),
    };
  }

  // ── What the rest of the mock asks ──

  /** Why the account can't start or be used now, or null when its sandbox is where it should be. */
  startRefusal(entry: MockInstance): ApiError | null {
    if (entry.status.state.kind === 'moving') return moveInProgress(entry);
    const missing = entry.status.diskMissing;
    return missing ? missingError(entry.instance.name, missing) : null;
  }

  /** Throws that instead. */
  refuseUse(entry: MockInstance): void {
    const refusal = this.startRefusal(entry);
    if (refusal) throw new DaemonError(refusal);
  }

  /** Throws while the account's sandbox moves, or any account's when none is given. */
  refuseWhileMoving(entry?: MockInstance): void {
    const moving = this.moves.find((move) => !entry || move.entry === entry);
    if (moving) throw new DaemonError(moveInProgress(moving.entry));
  }

  isMoving(): boolean {
    return this.moves.length > 0;
  }

  hasMissing(): boolean {
    return this.places.some((place) => place.missing);
  }

  /** Where a new account's sandbox goes; absent for the data folder. */
  placeForNew(name: string): { diskLocation?: DiskLocationId } {
    const id = this.runtime.state.preferences.newAccountDiskLocation;
    if (!id) return {};
    const { missing } = this.placeById(id);
    if (missing) throw new DaemonError(missingError(name, missing));
    return { diskLocation: id };
  }

  /** A new account is on the list. */
  created(): void {
    if (this.places.length > 0) this.changed();
  }

  /** The account is off the list. What it had in a place that can't be reached stays there. */
  deleted(entry: MockInstance): void {
    if (this.places.length === 0) return;
    const place = this.places.find((other) => other.id === entry.instance.diskLocation);
    if (place?.missing) {
      const { name } = entry.instance;
      place.leftovers.push({ name, bytes: this.bytesOf(entry) });
      this.tell({
        code: 'disk_leftover',
        instance: null,
        params: { path: place.path, accounts: name },
      });
    }
    this.changed();
  }

  /** The background service goes away in the middle of it; it says so once it is back. */
  interrupt(): void {
    for (const move of this.moves.splice(0)) {
      const stage = stageOf(move);
      const { entry, from, to } = move;
      move.stop();
      const hasSwitched = stage === 'confirming' || stage === 'removingOld';
      this.runtime.setStatus(entry, {
        state: { kind: 'stopped' },
        ...(hasSwitched
          ? { oldDisk: { path: from, bytes: this.bytesOf(entry), canGoBack: true } }
          : {}),
      });
      if (hasSwitched || stage === 'waiting') continue;
      this.onceBack(() =>
        this.tell({
          code: 'disk_move_unfinished',
          instance: entry.instance.id,
          params: { path: to },
        }),
      );
    }
  }

  /** All data is removed, the accounts included. */
  reset(): void {
    const had = this.places.length > 0;
    this.forget();
    if (had) this.changed();
  }

  /** What the folder picker answers in a scene; null leaves it as it is without one. */
  pickedFolder(): string | null {
    return this.picked;
  }

  health(): MockPlaceHealth[] {
    return this.places.map((place) => {
      const { availableBytes, isEncrypted } = volumeOf(place.path);
      return {
        path: place.path,
        availableBytes,
        isEncrypted,
        ...(place.missing ? { missing: place.missing } : {}),
        accounts: this.entriesIn(place.id).map((entry) => entry.instance.name),
        hasLeftovers: place.leftovers.length > 0,
      };
    });
  }

  // ── Places ──

  private dataFolder(): string {
    return isWindows()
      ? 'C:\\Users\\me\\AppData\\Local\\dev.zoe.claude-manager.dev'
      : this.runtime.systemStatus().dataDir;
  }

  private entry(id: string): MockInstance | undefined {
    return this.runtime.state.instances.find((entry) => entry.instance.id === id);
  }

  /** The accounts in a place, null for the data folder, in the person's order. */
  private entriesIn(id: DiskLocationId | null): MockInstance[] {
    return this.runtime
      .sortedInstances()
      .filter((entry) => (entry.instance.diskLocation ?? null) === id);
  }

  private bytesOf(entry: MockInstance): number {
    return this.runtime.state.diskUsage.get(entry.instance.id)?.linux ?? 0;
  }

  private placeById(id: DiskLocationId): Place {
    const place = this.places.find((other) => other.id === id);
    if (place) return place;
    throw new DaemonError(apiError('not_found', `place ${id} was not found`, { reference: id }));
  }

  private placeAt(path: string): Place | undefined {
    return this.places.find((place) => isSamePath(place.path, path));
  }

  private pathOf(entry: MockInstance): string {
    const id = entry.instance.diskLocation;
    return id ? this.placeById(id).path : this.dataFolder();
  }

  /** Knows the place at `path` from now on; null for the data folder. */
  private register(path: string): Place | null {
    if (isSamePath(path, this.dataFolder())) return null;
    const known = this.placeAt(path);
    if (known) return known;
    this.registered += 1;
    const place: Place = { id: locationId(this.registered), path, looks: 0, leftovers: [] };
    this.places.push(place);
    return place;
  }

  /** The account's sandbox is at `path` from now on. */
  private settle(entry: MockInstance, path: string): void {
    const place = this.register(path);
    if (place) entry.instance.diskLocation = place.id;
    else delete entry.instance.diskLocation;
    this.runtime.instanceChanged(entry);
  }

  private list(): DiskLocations {
    const accounts = (id: DiskLocationId | null, isMissing = false): DiskPlaceAccount[] =>
      this.entriesIn(id).map((entry) => {
        const instance = entry.instance.id;
        const bytes = this.bytesOf(entry);
        return isMissing ? { instance } : { instance, bytes, neededBytes: bytes + SPARE };
      });
    const { newAccountDiskLocation } = this.runtime.state.preferences;
    const path = this.dataFolder();
    return {
      default: { path, availableBytes: volumeOf(path).availableBytes, accounts: accounts(null) },
      locations: this.places.map((place) => ({
        id: place.id,
        path: place.path,
        ...(place.missing
          ? { missing: place.missing }
          : { availableBytes: volumeOf(place.path).availableBytes }),
        accounts: accounts(place.id, place.missing !== undefined),
      })),
      ...(newAccountDiskLocation ? { newAccounts: newAccountDiskLocation } : {}),
    };
  }

  private changed(): DiskLocations {
    const data = this.list();
    this.runtime.emit({ event: 'diskLocation.changed', data: structuredClone(data) });
    return data;
  }

  /** The folder's name decides: `Tiny` and `refuse-<reason>` can't hold sandboxes. */
  private check(folder: string): DiskFolderCheck {
    const name = baseName(folder);
    const reason = name === 'Tiny' ? 'not_enough_space' : /^refuse-([a-z_]+)$/.exec(name)?.[1];
    if (reason) throw new DaemonError(unusable(folder, reason, REFUSAL_PARAMS[reason]));
    if (isWithin(folder, this.dataFolder())) {
      throw new DaemonError(unusable(folder, 'own_folder'));
    }
    const path = placeIn(folder);
    const existing = this.placeAt(path);
    if (existing?.missing) throw new DaemonError(unusable(folder, 'disk_missing'));
    return { path, ...volumeOf(path), ...(existing ? { existing: existing.id } : {}) };
  }

  /** The place `to` names, checked as `diskLocation.check` does. */
  private resolve(to: DiskTarget): string {
    if (to.kind === 'default') return this.dataFolder();
    if (to.kind === 'folder') return this.check(to.path).path;
    const { path, missing } = this.placeById(to.id);
    if (missing) throw new DaemonError(unusable(path, 'disk_missing'));
    return path;
  }

  private setDefault({ to }: SetDefaultDiskLocation): DiskLocations {
    this.prefer(this.register(this.resolve(to))?.id ?? null);
    return this.changed();
  }

  private prefer(id: DiskLocationId | null): void {
    const { state } = this.runtime;
    if (state.preferences.newAccountDiskLocation === id) return;
    state.preferences = { ...state.preferences, newAccountDiskLocation: id };
    this.runtime.emit({ event: 'prefs.changed', data: structuredClone(state.preferences) });
  }

  private recheck(): DiskLocations {
    for (const place of this.places) {
      if (!place.missing) continue;
      place.looks += 1;
      if (place.looks >= LOOKS_UNTIL_BACK) this.bringBack(place);
    }
    return this.changed();
  }

  /** The scenes' missing disk is found by its own name, and by the one it has when it is back. */
  private relocate({ location, path }: RelocateDisks): DiskLocations {
    const place = this.placeById(location);
    const moved = placeIn(path);
    if (!isSamePath(moved, place.path)) {
      const disk = diskOf(moved);
      const isThere = disk === diskOf(place.path) || disk === diskOf(folders().renamed);
      if (!isThere) {
        const account = this.entriesIn(place.id)[0]?.instance.name;
        throw new DaemonError(unusable(path, 'not_here', account ? { account } : {}));
      }
      this.check(path);
    }
    this.bringBack(place, moved);
    return this.changed();
  }

  private lose(place: Place, cause: DiskMissingCause): void {
    const since = new Date(this.runtime.now());
    since.setHours(9, 41, 0, 0);
    const osError = osErrorOf(cause);
    place.looks = 0;
    place.missing = {
      path: place.path,
      cause,
      since: since.toISOString(),
      ...(osError ? { osError } : {}),
    };
    for (const entry of this.entriesIn(place.id)) {
      this.runtime.setStatus(entry, { diskMissing: place.missing });
    }
  }

  /** Accounts there can start again, and what deleted ones had left goes. */
  private bringBack(place: Place, path = place.path): void {
    place.path = path;
    place.missing = undefined;
    for (const entry of this.entriesIn(place.id)) {
      this.runtime.setStatus(entry, { diskMissing: undefined });
    }
    const leftovers = place.leftovers.splice(0);
    if (leftovers.length === 0) return;
    this.tell({
      code: 'disk_leftover_removed',
      instance: null,
      params: {
        path,
        accounts: leftovers.map(({ name }) => name).join('\n'),
        bytes: String(leftovers.reduce((sum, { bytes }) => sum + bytes, 0)),
      },
    });
  }

  // ── Moves ──

  private move({ instance, to }: MoveDisk): null {
    const entry = this.runtime.findInstance(instance);
    const { id, name } = entry.instance;
    this.refuseWhileMoving(entry);
    const { state, diskMissing } = entry.status;
    const isResting = state.kind === 'stopped' || state.kind === 'failed';
    if (!isResting || this.runtime.sessionCount(id) > 0) {
      throw new DaemonError(apiError('busy', 'the account is up', { account: name }));
    }
    if (diskMissing) throw new DaemonError(missingError(name, diskMissing));
    const path = this.resolve(to);
    if (isSamePath(path, this.pathOf(entry))) {
      throw new DaemonError(apiError('invalid_request', 'the sandbox is there already'));
    }
    const copied = shareMacDisk(this.pathOf(entry), path) ? 0 : this.bytesOf(entry);
    const needed = copied + SPARE;
    const { availableBytes } = volumeOf(path);
    if (needed > availableBytes) {
      const params = { needed: String(needed), available: String(availableBytes) };
      throw new DaemonError(unusable(path, 'not_enough_space', params));
    }
    this.begin(entry, path);
    return null;
  }

  private begin(entry: MockInstance, to: string): void {
    const isFirst = this.moves.length === 0;
    const move: Move = {
      entry,
      from: this.pathOf(entry),
      to,
      stages: isFirst ? [...STAGES] : ['waiting', ...STAGES],
      at: 0,
      spent: 0,
      end: this.planned,
      stop: () => {},
    };
    this.planned = null;
    this.moves.push(move);
    this.enter(move);
    if (isFirst) this.advance(move);
  }

  /** The account's state names the stage; how far it is goes out on its own. */
  private enter(move: Move): void {
    const { entry, to, stages } = move;
    this.runtime.setStatus(entry, {
      state: { kind: 'moving', to, stage: stageOf(move), stages: [...stages] },
    });
    this.report(move);
  }

  private report(move: Move): void {
    const stage = stageOf(move);
    const total = stage === 'copying' || stage === 'verifying' ? this.bytesOf(move.entry) : 0;
    const share = Math.min(1, Math.max(0, move.spent / (SECONDS[stage] * 1000)));
    this.runtime.emit({
      event: 'instance.moveDisk.progress',
      data: {
        instance: move.entry.instance.id,
        stage,
        // A little unevenness, as real disks have.
        done: Math.round(total * share ** 1.05),
        total,
      },
    });
  }

  private advance(move: Move): void {
    const { live } = this.runtime.options;
    const stage = stageOf(move);
    if (!live && this.held === stage) return;
    const length = SECONDS[stage] * 1000;
    move.stop = this.runtime.schedule(live ? TICK : 0, () => {
      move.spent = live ? move.spent + TICK : length;
      this.report(move);
      const breaks = move.end ? BREAKS[move.end] : undefined;
      if (breaks?.stage === stage && move.spent >= breaks.share * length) {
        this.finish(move, { kind: 'failed', error: this.breakError(move, breaks) });
      } else if (move.spent < length) {
        this.advance(move);
      } else {
        this.next(move);
      }
    });
  }

  private breakError(
    { entry, to }: Move,
    { reason, detail }: { reason: string; detail?: string },
  ): ApiError {
    return apiError('disk_move_failed', `moving the sandbox stopped: ${reason}`, {
      account: entry.instance.name,
      path: to,
      reason,
      ...(detail ? { detail } : {}),
    });
  }

  /** A stage is done. */
  private next(move: Move): void {
    const stage = stageOf(move);
    if (stage === 'switching') this.settle(move.entry, move.to);
    if (stage === 'confirming' && (move.end === 'start-failed' || move.end === 'not-checked')) {
      this.finishKeepingOld(move);
      return;
    }
    if (move.at === move.stages.length - 1) {
      const freed = this.bytesOf(move.entry);
      this.finish(move, { kind: 'moved', freed }, { oldDisk: undefined });
      return;
    }
    move.at += 1;
    move.spent = 0;
    this.enter(move);
    this.advance(move);
  }

  /** It is there, but nobody saw it start from there: the original stays. */
  private finishKeepingOld(move: Move): void {
    const { entry, from: path, end } = move;
    const { name, proxyId } = entry.instance;
    const oldDisk = { path, bytes: this.bytesOf(entry), canGoBack: true };
    if (end === 'not-checked') {
      const { proxies, hiddenProxies } = this.runtime.state;
      const proxy = [...proxies, ...hiddenProxies].find((other) => other.proxy.id === proxyId);
      const error = apiError('proxy_unreachable', 'could not connect to the proxy', {
        proxy: proxy?.proxy.name ?? name,
      });
      this.finish(move, { kind: 'notChecked', error }, { oldDisk });
      return;
    }
    const error = apiError('vm_start_failed', 'Linux did not start from its new place', {
      account: name,
      ...(isWindows() ? { reason: 'windows_disk_location_refused' } : {}),
    });
    this.finish(move, { kind: 'startFailed', error }, { oldDisk });
  }

  private finish(move: Move, outcome: DiskMoveOutcome, patch: Partial<InstanceStatus> = {}): void {
    const { entry, from, to } = move;
    move.stop();
    this.moves = this.moves.filter((other) => other !== move);
    this.runtime.setStatus(entry, { ...patch, state: { kind: 'stopped' }, lastError: null });
    this.runtime.emit({
      event: 'instance.moveDisk.ended',
      data: { instance: entry.instance.id, from, to, outcome },
    });
    this.changed();
    const next = this.moves[0];
    if (!next || stageOf(next) !== 'waiting') return;
    next.at += 1;
    this.enter(next);
    this.advance(next);
  }

  private cancel({ instance }: InstanceTarget): null {
    const entry = this.runtime.findInstance(instance);
    const move = this.moves.find((other) => other.entry === entry);
    if (!move || !CANCELLABLE.has(stageOf(move))) return null;
    move.stop();
    const isQuick = !this.runtime.options.live || stageOf(move) === 'waiting';
    move.stop = this.runtime.schedule(isQuick ? 0 : CANCELLING, () =>
      this.finish(move, { kind: 'cancelled' }),
    );
    return null;
  }

  private back({ instance }: InstanceTarget): null {
    const entry = this.runtime.findInstance(instance);
    this.refuseWhileMoving(entry);
    const { state, oldDisk } = entry.status;
    if (state.kind !== 'stopped' && state.kind !== 'failed') {
      const params = { account: entry.instance.name };
      throw new DaemonError(apiError('busy', 'the account is up', params));
    }
    if (!oldDisk?.canGoBack) {
      throw new DaemonError(apiError('invalid_request', 'there is nothing to go back to'));
    }
    const missing = this.placeAt(oldDisk.path)?.missing;
    if (missing) throw new DaemonError(missingError(entry.instance.name, missing));
    this.settle(entry, oldDisk.path);
    this.runtime.setStatus(entry, {
      state: { kind: 'stopped' },
      lastError: null,
      oldDisk: undefined,
    });
    this.changed();
    return null;
  }

  private removeOld({ instance }: InstanceTarget): null {
    const entry = this.runtime.findInstance(instance);
    this.refuseWhileMoving(entry);
    if (!entry.status.oldDisk) return null;
    if (entry.status.oldDisk.isUsedElsewhere) {
      throw new DaemonError(
        apiError('internal', 'could not delete the files a disk move left', {
          reason: 'used_elsewhere',
        }),
      );
    }
    this.runtime.setStatus(entry, { oldDisk: undefined });
    this.changed();
    return null;
  }

  private keepOld({ instance }: InstanceTarget): null {
    const entry = this.runtime.findInstance(instance);
    this.refuseWhileMoving(entry);
    const { oldDisk } = entry.status;
    if (!oldDisk?.isUsedElsewhere || oldDisk.canGoBack) {
      throw new DaemonError(
        apiError('invalid_request', 'they are not another computer’s for good'),
      );
    }
    this.runtime.setStatus(entry, { oldDisk: undefined });
    return null;
  }

  // ── Scenes ──

  /** Starts over from the sample accounts, all in the data folder, and sets one scene up. */
  play(scene: MockDiskScene, lifecycle: Lifecycle): void {
    this.forget();
    const paths = folders();
    this.picked = paths.external;
    const refusal = DISK_REFUSALS.find((reason) => scene === `refuse:${reason}`);
    if (refusal) this.picked = `${paths.refused}refuse-${refusal}`;
    switch (scene) {
      case 'external':
        this.occupy(paths.external, [ids.personal, ids.research]);
        break;
      case 'moving':
        this.startMoves([ids.work, ids.personal, ids.research], 'copying', lifecycle);
        break;
      case 'moving-late':
        this.startMoves([ids.work], 'confirming', lifecycle);
        break;
      case 'queue':
        this.startMoves([ids.research, ids.work, ids.personal, ids.clientA], 'copying', lifecycle);
        break;
      case 'missing':
        this.picked = paths.renamed;
        this.loseExternal('notConnected', lifecycle);
        break;
      case 'folder-missing':
        this.picked = paths.putElsewhere;
        this.loseExternal('folderMissing', lifecycle);
        break;
      case 'refused':
        this.loseExternal('refused', lifecycle);
        break;
      case 'no-permission':
        this.loseExternal('noPermission', lifecycle);
        break;
      case 'unreadable':
        this.loseExternal('unreadable', lifecycle);
        break;
      case 'start-failed':
      case 'not-checked':
      case 'mismatch':
      case 'target-lost':
      case 'target-full':
      case 'copy-error':
        this.planned = scene;
        break;
      case 'old-left':
        this.leaveOld({ canGoBack: true }, lifecycle);
        break;
      case 'old-waits':
        this.leaveOld({ canGoBack: false }, lifecycle);
        break;
      case 'old-theirs':
        this.leaveOld({ canGoBack: false, isUsedElsewhere: true }, lifecycle);
        break;
      case 'leftover':
        this.leaveLeftovers();
        break;
      case 'unfinished':
        this.tell({
          code: 'disk_move_unfinished',
          instance: ids.research,
          params: { path: placeIn(paths.external) },
        });
        break;
      case 'unencrypted':
        this.picked = paths.unencrypted;
        break;
      case 'other-users':
        this.picked = paths.otherUsers;
        break;
      case 'long':
        this.picked = paths.long;
        this.occupy(paths.long, [ids.personal, ids.research]);
        break;
      case 'many':
        this.addCrowd();
        break;
    }
    this.changed();
  }

  /** Back to all in the data folder, with nothing moving, missing or left over. */
  private forget(): void {
    const { state } = this.runtime;
    this.round += 1;
    this.planned = null;
    this.held = null;
    this.picked = null;
    this.registered = 0;
    for (const move of this.moves.splice(0)) move.stop();
    this.places = [];
    for (const id of this.crowd.splice(0)) {
      if (!this.entry(id)) continue;
      state.instances = state.instances.filter((entry) => entry.instance.id !== id);
      state.diskUsage.delete(id);
      this.runtime.emit({ event: 'instance.removed', data: { id } });
    }
    for (const entry of state.instances) {
      const { status } = entry;
      const isMoving = status.state.kind === 'moving';
      if (isMoving || status.diskMissing || status.oldDisk) {
        this.runtime.setStatus(entry, {
          state: isMoving ? { kind: 'stopped' } : status.state,
          diskMissing: undefined,
          oldDisk: undefined,
        });
      }
      if (!entry.instance.diskLocation) continue;
      delete entry.instance.diskLocation;
      this.runtime.instanceChanged(entry);
    }
    this.prefer(null);
  }

  /** New accounts go in a folder, and those named are there already. */
  private occupy(folder: string, accounts: readonly string[]): Place | null {
    const path = placeIn(folder);
    const place = this.register(path);
    for (const id of accounts) {
      const entry = this.entry(id);
      if (entry) this.settle(entry, path);
    }
    this.prefer(place?.id ?? null);
    return place;
  }

  private loseExternal(cause: DiskMissingCause, lifecycle: Lifecycle): void {
    const accounts = [ids.personal, ids.research];
    for (const id of accounts) {
      const entry = this.entry(id);
      if (entry) lifecycle.rest(entry);
    }
    const place = this.occupy(folders().external, accounts);
    if (place) this.lose(place, cause);
  }

  /** Every account named is on its way to the external disk; the first is in `stage` already. */
  private startMoves(
    accounts: readonly string[],
    stage: DiskMoveStage,
    lifecycle: Lifecycle,
  ): void {
    const place = this.occupy(folders().external, []);
    if (!place) return;
    for (const id of accounts) {
      const entry = this.entry(id);
      if (!entry) continue;
      lifecycle.rest(entry);
      this.begin(entry, place.path);
    }
    const first = this.moves[0];
    if (!first) return;
    first.stop();
    this.held = stage;
    first.at = first.stages.indexOf(stage);
    const isLate = first.at > first.stages.indexOf('switching');
    first.spent = isLate ? -LINGERS : SECONDS[stage] * 1000 * 0.38;
    if (isLate) this.settle(first.entry, place.path);
    this.enter(first);
    this.advance(first);
  }

  private leaveOld(old: Omit<OldDisk, 'path' | 'bytes'>, lifecycle: Lifecycle): void {
    const entry = this.entry(ids.research);
    if (!entry) return;
    lifecycle.rest(entry);
    this.occupy(folders().external, [ids.research]);
    const oldDisk = { path: this.dataFolder(), bytes: 23_400_000_000, ...old };
    this.runtime.setStatus(entry, { oldDisk });
  }

  /** Two accounts were deleted while their disk was away; then it is connected again. */
  private leaveLeftovers(): void {
    const place = this.occupy(folders().external, []);
    if (!place) return;
    place.leftovers.push({ name: 'Client B', bytes: 9.6 * GB }, { name: 'Trial', bytes: 4.1 * GB });
    this.lose(place, 'notConnected');
    const { round } = this;
    this.tell(
      {
        code: 'disk_leftover',
        instance: null,
        params: { path: place.path, accounts: 'Client B\nTrial' },
      },
      () =>
        this.runtime.schedule(this.runtime.options.live ? 6_000 : 0, () => {
          if (round !== this.round || !place.missing) return;
          this.bringBack(place);
          this.changed();
        }),
    );
  }

  private addCrowd(): void {
    const { state } = this.runtime;
    const model = this.entry(ids.research);
    if (!model) return;
    CROWD.forEach((name, index) => {
      const slot = state.nextSlot;
      state.nextSlot += 1;
      const id = `0192f7a0-00d2-7000-8000-${String(slot).padStart(12, '0')}`;
      const entry: MockInstance = {
        ...structuredClone(model),
        instance: {
          ...structuredClone(model.instance),
          id,
          slot,
          name,
          color: COLORS[(slot - 1) % COLORS.length] ?? 'blue',
          sortOrder: slot,
        },
        status: {
          state: { kind: 'stopped' },
          since: this.runtime.timestamp(),
          sessions: 0,
          pendingRestart: false,
          signedInAs: null,
          lastError: null,
        },
      };
      state.instances.push(entry);
      state.diskUsage.set(id, { linux: (22 + index * 31) * 100_000_000 });
      this.crowd.push(id);
      this.runtime.emit({ event: 'instance.changed', data: this.runtime.view(entry) });
    });
  }

  // ── Notices ──

  private onceBack(task: () => void): void {
    const stop = this.runtime.onConnectionChange((state) => {
      if (state !== 'connected') return;
      stop();
      task();
    });
  }

  /** Says it once the app can hear it, and does what comes after. */
  private tell(notice: Notice, after: () => void = () => {}): void {
    const { runtime, round } = this;
    if (runtime.connectionState() !== 'connected') {
      this.onceBack(() => {
        if (round === this.round) this.tell(notice, after);
      });
      return;
    }
    runtime.schedule(runtime.options.live ? NOTICE_AFTER : 0, () => {
      if (round !== this.round) return;
      runtime.emit({ event: 'notice', data: notice });
      after();
    });
  }
}
