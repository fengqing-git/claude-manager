import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { toApiError } from '../errors';
import type { ApiError, DaemonEvent, DiskMoveEnded, DiskTarget, Notice } from '../types';
import {
  DISK_REFUSALS,
  DISK_SCENES,
  type MockDiskScene,
  PLACE_FOLDER,
  T7,
  T7_LOCATION,
  T7_PLACE,
} from './disks';
import { ids } from './fixtures';
import { createMockConnection, type MockConnection } from './index';

const TO_T7: DiskTarget = { kind: 'folder', path: T7 };

let connection: MockConnection | null = null;

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  connection?.dispose();
  connection = null;
  vi.useRealTimers();
});

/** Lets everything due by then happen; without background activity a move takes no time. */
const pass = (milliseconds = 50) => vi.advanceTimersByTimeAsync(milliseconds);

async function setup(scene?: MockDiskScene, live = false) {
  connection = createMockConnection({ live, latency: 0 });
  const { client, host, scenarios } = connection;
  const events: DaemonEvent[] = [];
  client.subscribe((event) => {
    events.push(event);
  });
  await pass(live ? 250 : 0);
  if (scene) scenarios.disks(scene);
  await pass(live ? 0 : 50);

  const account = (instance: string) => client.call('instance.get', { instance });
  const places = () => client.call('diskLocation.list', null);
  const move = (instance: string, to = TO_T7) => client.call('instance.moveDisk', { instance, to });
  const ends = () =>
    events.flatMap((event): DiskMoveEnded[] =>
      event.event === 'instance.moveDisk.ended' ? [event.data] : [],
    );
  const notices = () =>
    events.flatMap((event): Notice[] => (event.event === 'notice' ? [event.data] : []));
  return { client, host, scenarios, events, account, places, move, ends, notices };
}

function refusalOf(request: Promise<unknown>): Promise<ApiError> {
  return request.then(() => {
    throw new Error('it was not refused');
  }, toApiError);
}

describe('mock sandbox places', () => {
  it('keeps every sandbox in the data folder until someone chooses another place', async () => {
    const { places, host } = await setup();
    const { default: home, locations, newAccounts } = await places();
    expect(home.accounts.map(({ instance }) => instance)).toEqual([
      ids.work,
      ids.personal,
      ids.clientA,
      ids.research,
    ]);
    for (const { bytes = 0, neededBytes = 0 } of home.accounts) {
      expect(neededBytes).toBeGreaterThan(bytes);
    }
    expect(locations).toEqual([]);
    expect(newAccounts).toBeUndefined();
    const picked = host.pickFolder();
    await pass(300);
    expect(await picked).not.toContain('/Volumes/T7');
  });

  it('says what it found of a folder by its name', async () => {
    const { client } = await setup();
    const check = (path: string) => client.call('diskLocation.check', { path });
    expect(await check(T7)).toEqual({
      path: T7_PLACE,
      availableBytes: 410_000_000_000,
      fileSystem: 'APFS',
      isExternal: true,
      isEncrypted: true,
    });
    expect(await check(T7_PLACE)).toMatchObject({ path: T7_PLACE });
    expect(await check('/Volumes/Archive')).toMatchObject({ isExternal: true, isEncrypted: false });
    expect(await check('/Users/me/Sandboxes')).toMatchObject({
      path: `/Users/me/Sandboxes/${PLACE_FOLDER}`,
      isExternal: false,
    });
    expect(await refusalOf(check('/Volumes/Tiny'))).toMatchObject({
      code: 'disk_location_unusable',
      params: { reason: 'not_enough_space', needed: '23400000000', available: '6000000000' },
    });
  });

  it.each(DISK_REFUSALS)('refuses the folder picked for %s', async (reason) => {
    const { client, host } = await setup(`refuse:${reason}`);
    const picked = host.pickFolder();
    await pass(300);
    const path = (await picked) ?? '';
    const error = await refusalOf(client.call('diskLocation.check', { path }));
    expect(error).toMatchObject({ code: 'disk_location_unusable', params: { path, reason } });
  });

  it('puts new accounts where the person said, and keeps the preference in step', async () => {
    const { client, places, events } = await setup();
    const chosen = await client.call('diskLocation.setDefault', { to: TO_T7 });
    expect(chosen.newAccounts).toBe(T7_LOCATION);
    expect(chosen.locations).toMatchObject([{ id: T7_LOCATION, path: T7_PLACE, accounts: [] }]);
    expect((await client.call('prefs.get', null)).newAccountDiskLocation).toBe(T7_LOCATION);
    expect(events.map(({ event }) => event)).toContain('prefs.changed');

    const created = await client.call('instance.create', { name: 'Trial', timezone: 'Asia/Tokyo' });
    expect(created.instance.diskLocation).toBe(T7_LOCATION);
    expect((await places()).locations[0]?.accounts).toMatchObject([
      { instance: created.instance.id },
    ]);

    const back = await client.call('diskLocation.setDefault', { to: { kind: 'default' } });
    expect(back.newAccounts).toBeUndefined();
    expect((await client.call('prefs.get', null)).newAccountDiskLocation).toBeNull();
  });
});

describe('mock sandbox moves', () => {
  it('goes stage by stage and ends with the account in its new place', async () => {
    const { account, places, move, ends, events } = await setup();
    const from = (await places()).default.path;
    expect(await move(ids.research)).toBeNull();
    expect((await account(ids.research)).status.state).toMatchObject({
      kind: 'moving',
      to: T7_PLACE,
    });
    await pass();

    const stages = events.flatMap((event) => {
      if (event.event !== 'instance.status') return [];
      const { state } = event.data.status;
      return state.kind === 'moving' ? [state.stage] : [];
    });
    expect(stages).toEqual([
      'preparing',
      'copying',
      'verifying',
      'switching',
      'confirming',
      'removingOld',
    ]);
    const outcome = { kind: 'moved', freed: 22_600_000_000 };
    expect(ends()).toEqual([{ instance: ids.research, from, to: T7_PLACE, outcome }]);
    expect(events.slice(-3).map(({ event }) => event)).toEqual([
      'instance.status',
      'instance.moveDisk.ended',
      'diskLocation.changed',
    ]);
    const { instance, status } = await account(ids.research);
    expect(instance.diskLocation).toBe(T7_LOCATION);
    expect(status.state).toEqual({ kind: 'stopped' });
    expect(status.oldDisk).toBeUndefined();
    expect((await places()).locations).toMatchObject([
      { id: T7_LOCATION, path: T7_PLACE, accounts: [{ instance: ids.research }] },
    ]);
  });

  it('reports the bytes four times a second while it copies', async () => {
    const { move, events } = await setup(undefined, true);
    await move(ids.research);
    await pass(9_000);
    const copied = events.flatMap((event) =>
      event.event === 'instance.moveDisk.progress' && event.data.stage === 'copying'
        ? [event.data]
        : [],
    );
    expect(copied.length).toBeGreaterThan(28);
    expect(copied.length).toBeLessThan(36);
    expect(copied.every(({ total }) => total === 22_600_000_000)).toBe(true);
    expect(copied.map(({ done }) => done)).toEqual(
      copied.map(({ done }) => done).toSorted((a, b) => a - b),
    );
  });

  it('refuses an account that is up, and a place it is in already', async () => {
    const { move } = await setup('external');
    expect((await refusalOf(move(ids.personal))).code).toBe('busy');
    expect((await refusalOf(move(ids.research))).code).toBe('invalid_request');
    expect(await move(ids.research, { kind: 'default' })).toBeNull();
  });

  it('moves one at a time, and calls off one that waits or copies', async () => {
    const { client, account, ends } = await setup('queue');
    const stateOf = async (instance: string) => (await account(instance)).status.state;
    expect(await stateOf(ids.research)).toMatchObject({ kind: 'moving', stage: 'copying' });
    for (const waiting of [ids.work, ids.personal, ids.clientA]) {
      expect(await stateOf(waiting)).toMatchObject({ kind: 'moving', stage: 'waiting' });
    }

    await client.call('instance.moveDisk.cancel', { instance: ids.personal });
    await pass();
    expect(await stateOf(ids.personal)).toEqual({ kind: 'stopped' });
    expect(await stateOf(ids.work)).toMatchObject({ stage: 'waiting' });

    await client.call('instance.moveDisk.cancel', { instance: ids.research });
    await pass();
    expect(ends().map(({ instance, outcome }) => [instance, outcome.kind])).toEqual([
      [ids.personal, 'cancelled'],
      [ids.research, 'cancelled'],
    ]);
    expect((await account(ids.research)).instance.diskLocation).toBeUndefined();
    expect(await stateOf(ids.work)).toMatchObject({ kind: 'moving', stage: 'copying' });
    expect(await stateOf(ids.clientA)).toMatchObject({ kind: 'moving', stage: 'waiting' });
  });

  it('is past calling off once the copy is the account’s sandbox', async () => {
    const { client, account, ends } = await setup('moving-late');
    expect(await client.call('instance.moveDisk.cancel', { instance: ids.work })).toBeNull();
    await pass();
    expect(ends()).toEqual([]);
    const { instance, status } = await account(ids.work);
    expect(status.state).toMatchObject({ kind: 'moving', stage: 'confirming' });
    expect(instance.diskLocation).toBe(T7_LOCATION);
  });

  it('refuses whatever needs the sandbox meanwhile', async () => {
    const { client, move } = await setup('moving');
    const instance = ids.work;
    const archive = { path: '/tmp/work.cmaccount', password: 'long enough password' };
    const asked = [
      client.call('instance.start', { instance, wait: false }),
      client.call('instance.delete', { id: instance, confirm: 'claude1', deleteProxy: false }),
      client.call('account.archive.create', {
        instanceId: instance,
        ...archive,
        overwrite: false,
        withoutBrowser: false,
      }),
      client.call('browser.open', { instance }),
      move(instance),
    ];
    const refusals = await Promise.all(asked.map((request) => refusalOf(request)));
    for (const refusal of refusals) {
      expect(refusal).toMatchObject({
        code: 'disk_move_in_progress',
        params: { account: 'Work' },
      });
    }
  });

  it.each([
    ['mismatch', 'mismatch'],
    ['target-lost', 'target_lost'],
    ['target-full', 'target_full'],
    ['copy-error', 'copy'],
  ] as const)('leaves the sandbox where it was after %s, once', async (scene, reason) => {
    const { account, move, ends } = await setup(scene);
    await move(ids.research);
    await pass();
    expect(ends()[0]?.outcome).toMatchObject({
      kind: 'failed',
      error: { code: 'disk_move_failed', params: { account: 'Research', path: T7_PLACE, reason } },
    });
    const { instance, status } = await account(ids.research);
    expect(instance.diskLocation).toBeUndefined();
    expect(status.state).toEqual({ kind: 'stopped' });

    await move(ids.research);
    await pass();
    expect(ends()[1]?.outcome.kind).toBe('moved');
  });

  it('goes back to where a sandbox that did not start was, without copying', async () => {
    const { client, account, places, move, ends } = await setup('start-failed');
    const { path } = (await places()).default;
    await move(ids.research);
    await pass();
    expect(ends()[0]?.outcome).toMatchObject({
      kind: 'startFailed',
      error: { code: 'vm_start_failed', params: { account: 'Research' } },
    });
    const moved = await account(ids.research);
    expect(moved.instance.diskLocation).toBe(T7_LOCATION);
    expect(moved.status.oldDisk).toEqual({ path, bytes: 22_600_000_000, canGoBack: true });

    await client.call('instance.moveDisk.back', { instance: ids.research });
    const back = await account(ids.research);
    expect(back.instance.diskLocation).toBeUndefined();
    expect(back.status.oldDisk).toBeUndefined();
    const again = client.call('instance.moveDisk.back', { instance: ids.research });
    expect((await refusalOf(again)).code).toBe('invalid_request');
  });

  it('keeps the old copy of an unchecked move until the account has started', async () => {
    const { client, account, move, ends } = await setup('not-checked');
    await move(ids.research);
    await pass();
    expect(ends()[0]?.outcome).toMatchObject({
      kind: 'notChecked',
      error: { code: 'proxy_unreachable' },
    });
    expect((await account(ids.research)).status.oldDisk?.canGoBack).toBe(true);

    const started = client.call('instance.start', { instance: ids.research, wait: true });
    await pass(20_000);
    expect((await started).state.kind).toBe('running');
    const { status } = await account(ids.research);
    expect(status.oldDisk).toBeUndefined();
  });

  it('deletes the old copy when asked to', async () => {
    const { client, account } = await setup('old-waits');
    const old = (await account(ids.research)).status.oldDisk;
    expect(old).toMatchObject({ bytes: 23_400_000_000, canGoBack: false });
    await client.call('instance.moveDisk.removeOld', { instance: ids.research });
    const { instance, status } = await account(ids.research);
    expect(status.oldDisk).toBeUndefined();
    expect(instance.diskLocation).toBe(T7_LOCATION);
  });

  it('keeps what another computer uses by now', async () => {
    const { client, account } = await setup('old-theirs');
    await expect(
      client.call('instance.moveDisk.removeOld', { instance: ids.research }),
    ).rejects.toMatchObject({ apiError: { params: { reason: 'used_elsewhere' } } });
    expect((await account(ids.research)).status.oldDisk?.isUsedElsewhere).toBe(true);
    const started = client.call('instance.start', { instance: ids.research, wait: true });
    await pass(20_000);
    expect((await started).state.kind).toBe('running');
    expect((await account(ids.research)).status.oldDisk?.isUsedElsewhere).toBe(true);

    const keep = () => client.call('instance.moveDisk.keepOld', { instance: ids.research });
    await keep();
    expect((await account(ids.research)).status.oldDisk).toBeUndefined();
    expect((await refusalOf(keep())).code).toBe('invalid_request');
  });

  it.each<MockDiskScene>(['old-left', 'old-waits'])(
    'goes on telling of an old copy that is not another computer’s (%s)',
    async (scene) => {
      const { client, account } = await setup(scene);
      const kept = client.call('instance.moveDisk.keepOld', { instance: ids.research });
      expect((await refusalOf(kept)).code).toBe('invalid_request');
      expect((await account(ids.research)).status.oldDisk).toBeDefined();
    },
  );

  it('says after a crash that a move was called off', async () => {
    const { scenarios, account, notices, ends } = await setup('moving');
    scenarios.crash();
    await pass(3_000);
    expect(notices().map(({ code }) => code)).toEqual(['daemon_recovered', 'disk_move_unfinished']);
    expect(notices()[1]).toMatchObject({ instance: ids.work, params: { path: T7_PLACE } });
    expect(ends()).toEqual([]);
    expect((await account(ids.work)).status.state).toEqual({ kind: 'stopped' });
  });
});

describe('mock places that can’t be reached', () => {
  it.each([
    ['missing', 'notConnected', 'not_connected'],
    ['folder-missing', 'folderMissing', 'folder_missing'],
    ['refused', 'refused', 'refused'],
    ['no-permission', 'noPermission', 'no_permission'],
    ['unreadable', 'unreadable', 'unreadable'],
  ] as const)('keeps accounts from starting while %s', async (scene, cause, reason) => {
    const { client, account, places } = await setup(scene);
    const [place] = (await places()).locations;
    expect(place).toMatchObject({ path: T7_PLACE, missing: { path: T7_PLACE, cause } });
    expect(place).not.toHaveProperty('availableBytes');
    expect(place?.accounts).toEqual([{ instance: ids.personal }, { instance: ids.research }]);
    expect((await account(ids.research)).status.diskMissing).toEqual(place?.missing);
    const start = client.call('instance.start', { instance: ids.research, wait: false });
    expect(await refusalOf(start)).toMatchObject({
      code: 'disk_missing',
      params: { account: 'Research', path: T7_PLACE, reason },
    });
  });

  it('counts only part of the storage, and the checks say why', async () => {
    const { client } = await setup('missing');
    const usage = client.call('system.diskUsage', null);
    await pass(800);
    expect((await usage).isPartial).toBe(true);
    const doctor = client.call('system.doctor', null);
    await pass(2_000);
    expect(await doctor).toContainEqual({
      id: 'disk_location',
      status: 'error',
      outcome: 'missing',
      params: { path: T7_PLACE, accounts: 'Personal, Research' },
      fix: null,
    });
  });

  it('finds the place again at the second look', async () => {
    const { client, account } = await setup('missing');
    const first = await client.call('diskLocation.recheck', null);
    expect(first.locations[0]?.missing).toBeDefined();
    const second = await client.call('diskLocation.recheck', null);
    expect(second.locations[0]?.missing).toBeUndefined();
    expect((await account(ids.research)).status.diskMissing).toBeUndefined();
  });

  it('takes the folder that holds the place now, and no other', async () => {
    const { client, host, account } = await setup('missing');
    const relocate = (path: string) =>
      client.call('diskLocation.relocate', { location: T7_LOCATION, path });
    expect(await refusalOf(relocate('/Volumes/Archive'))).toMatchObject({
      code: 'disk_location_unusable',
      params: { path: '/Volumes/Archive', reason: 'not_here', account: 'Personal' },
    });
    const picked = host.pickFolder();
    await pass(300);
    const found = await relocate((await picked) ?? '');
    expect(found.locations).toMatchObject([
      { id: T7_LOCATION, path: `/Volumes/T7 1/${PLACE_FOLDER}` },
    ]);
    expect(found.locations[0]?.missing).toBeUndefined();
    expect((await account(ids.personal)).status.diskMissing).toBeUndefined();
  });

  it('tells what a deleted account left there, and when that is gone', async () => {
    const { client, notices } = await setup('missing');
    const deleted = client.call('instance.delete', {
      id: ids.research,
      confirm: 'claude4',
      deleteProxy: false,
    });
    await pass(1_000);
    await deleted;
    await client.call('diskLocation.recheck', null);
    await client.call('diskLocation.recheck', null);
    await pass();
    expect(notices()).toEqual([
      {
        code: 'disk_leftover',
        instance: null,
        params: { path: T7_PLACE, accounts: 'Research' },
      },
      {
        code: 'disk_leftover_removed',
        instance: null,
        params: { path: T7_PLACE, accounts: 'Research', bytes: '22600000000' },
      },
    ]);
  });
});

describe('mock disk scenes', () => {
  it.each(DISK_SCENES)('sets %s up before and after connecting', async (scene) => {
    connection = createMockConnection({ live: false, latency: 0 });
    const { client, scenarios } = connection;
    scenarios.disks(scene);
    await pass();
    const before = await client.call('diskLocation.list', null);
    scenarios.disks(scene);
    await pass();
    const after = await client.call('diskLocation.list', null);
    expect(after.locations.map(({ path }) => path)).toEqual(
      before.locations.map(({ path }) => path),
    );
    expect(after.newAccounts).toBe(before.newAccounts);
  });

  it('starts over from the sample accounts each time', async () => {
    const { client, scenarios, places } = await setup('many');
    expect(await client.call('instance.list', null)).toHaveLength(12);
    scenarios.disks('missing');
    scenarios.disks('moving');
    scenarios.disks('unencrypted');
    const accounts = await client.call('instance.list', null);
    expect(accounts).toHaveLength(4);
    for (const { instance, status } of accounts) {
      expect(status.state.kind).not.toBe('moving');
      expect(status.diskMissing).toBeUndefined();
      expect(instance.diskLocation).toBeUndefined();
    }
    expect((await places()).locations).toEqual([]);
  });

  it('tells of sandboxes left behind, then that they are gone', async () => {
    const { notices } = await setup('leftover');
    expect(notices().map(({ code }) => code)).toEqual(['disk_leftover', 'disk_leftover_removed']);
    expect(notices()[1]?.params?.accounts).toBe('Client B\nTrial');
  });
});
