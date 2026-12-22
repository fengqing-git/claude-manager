import { afterEach, describe, expect, it, vi } from 'vitest';
import type { InstanceStatus } from '../types';
import { createMockConnection, type MockConnection } from '.';
import { ids } from './fixtures';

const quiet = () => createMockConnection({ live: false, latency: 0 });
const start = ({ client }: MockConnection, instance: string): Promise<InstanceStatus> =>
  client.call('instance.start', { instance, wait: true });
const read = async ({ client }: MockConnection, instance: string) =>
  (await client.call('instance.get', { instance })).instance;

afterEach(() => {
  vi.useRealTimers();
});

describe('the mock’s accounts that follow their proxy', () => {
  it('hear where it comes out before they start', async () => {
    const connection = quiet();
    const { instance } = await connection.client.call('instance.create', {
      name: 'Coast',
      proxyId: ids.tokyo,
    });
    expect(instance).toMatchObject({ followProxyRegion: true, isTimezoneSettled: false });
    expect((await start(connection, instance.id)).state.kind).toBe('running');
    expect(await read(connection, instance.id)).toMatchObject({
      environment: { timezone: 'Asia/Tokyo', locale: 'ja_JP.UTF-8' },
      isTimezoneSettled: true,
    });
    connection.dispose();
  }, 20_000);

  it('do not start when nothing can tell, until the time zone is chosen by hand', async () => {
    const connection = quiet();
    connection.scenarios.placeUnknown(4);
    const failed = { kind: 'failed', error: { code: 'proxy_location_unknown' } };
    const { status } = await connection.client.call('instance.get', { instance: ids.research });
    expect(status.state).toMatchObject(failed);
    // Trying again looks again, and finds out as little.
    expect((await start(connection, ids.research)).state).toMatchObject(failed);

    await connection.client.call('instance.update', {
      id: ids.research,
      patch: { timezone: 'Asia/Taipei' },
    });
    expect(await read(connection, ids.research)).toMatchObject({
      followProxyRegion: false,
      isTimezoneSettled: true,
    });
    expect((await start(connection, ids.research)).state.kind).toBe('running');
    connection.dispose();
  }, 30_000);

  it('ask their proxy before Linux is downloaded, and once more after', async () => {
    vi.useFakeTimers();
    const connection = quiet();
    const { client, scenarios } = connection;
    scenarios.resetToFirstLaunch();
    const phases: string[] = [];
    client.subscribe((event) => {
      if (event.event !== 'instance.status' || event.data.instance !== ids.research) return;
      const { state } = event.data.status;
      if (state.kind === 'starting' && state.phase !== phases.at(-1)) phases.push(state.phase);
    });
    void start(connection, ids.research);
    void client.call('components.install', { id: 'linux' });
    await vi.advanceTimersByTimeAsync(60_000);
    expect(phases.slice(0, 4)).toEqual([
      'checkingProxy',
      'waitingForDownload',
      'checkingProxy',
      'preparingDisk',
    ]);
    connection.dispose();
  });

  it('get their time zone back when the app says, later, that it was chosen', async () => {
    const connection = quiet();
    const { client } = connection;
    const { environment } = await read(connection, ids.research);
    await client.call('instance.update', { id: ids.research, patch: { proxyId: ids.tokyo } });
    const followed = {
      environment: { timezone: 'Asia/Tokyo', locale: environment.locale },
      isTimezoneSettled: true,
    };
    await vi.waitFor(
      async () => expect(await read(connection, ids.research)).toMatchObject(followed),
      3_000,
    );
    await client.call('instance.update', { id: ids.research, patch: { followProxyRegion: false } });
    expect(await read(connection, ids.research)).toMatchObject({
      environment,
      followProxyRegion: false,
    });
    connection.dispose();
  });

  it('do not stop following with a time zone nobody chose', async () => {
    const connection = quiet();
    const { client } = connection;
    const refused = { apiError: { code: 'invalid_request' } };
    const stop = { followProxyRegion: false };
    await expect(
      client.call('instance.update', { id: ids.clientA, patch: stop }),
    ).rejects.toMatchObject(refused);
    await expect(client.call('instance.create', { name: 'Coast', ...stop })).rejects.toMatchObject(
      refused,
    );
    // Of an account from an older version, the app knows that its time zone was chosen.
    await client.call('instance.update', { id: ids.research, patch: stop });
    expect(await read(connection, ids.research)).toMatchObject({
      ...stop,
      isTimezoneSettled: true,
    });
    connection.dispose();
  });
});
