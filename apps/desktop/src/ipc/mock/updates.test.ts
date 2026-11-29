import { waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import type { UpdateStatus } from '../types';
import { MOCK_APPLICATIONS_APP, MOCK_DOWNLOADED_APP } from './appLocation';
import { nextVersion } from './updates';

async function connect() {
  const connection = createMockConnection({ live: false, latency: 0 });
  await connection.client.call('update.status', null);
  const changes: UpdateStatus[] = [];
  connection.client.subscribe((event) => {
    if (event.event === 'update.changed') changes.push(event.data);
  });
  return { connection, changes };
}

describe('the mock updater', () => {
  it('starts on the current version with nothing newer', async () => {
    const { connection } = await connect();
    const status = await connection.client.call('update.check', null);
    expect(status).toMatchObject({ current: __APP_VERSION__, required: false });
    expect(status.latest).toBeUndefined();
    expect(status.state.kind).toBe('idle');
    connection.dispose();
  });

  it('downloads with progress, then installs and comes back as the new version', async () => {
    const { connection, changes } = await connect();
    const { client, host } = connection;
    connection.scenarios.appUpdate('available');
    const started = await client.call('update.download', null);
    expect(started.state.kind).toBe('downloading');
    await waitFor(() => expect(changes.at(-1)?.state.kind).toBe('ready'));
    expect(changes.some((status) => status.state.kind === 'downloading')).toBe(true);

    await host.installUpdate();
    await waitFor(async () =>
      expect(await client.call('update.status', null)).toMatchObject({
        current: nextVersion(__APP_VERSION__),
        state: { kind: 'idle' },
      }),
    );
    connection.dispose();
  });

  it('reports a download that fails verification, and an install that fails', async () => {
    const { connection, changes } = await connect();
    connection.scenarios.appUpdate('failed');
    await waitFor(() =>
      expect(changes.at(-1)?.state).toMatchObject({
        kind: 'failed',
        error: { code: 'update_invalid' },
      }),
    );
    connection.scenarios.appUpdate('installFails');
    await expect(connection.host.installUpdate()).rejects.toMatchObject({
      apiError: { code: 'update_failed' },
    });
    connection.dispose();
  });

  it('refuses to install from a read-only place before stopping anything, until moved', async () => {
    const { connection } = await connect();
    const { client, host } = connection;
    expect(await host.appLocation()).toEqual({
      path: MOCK_APPLICATIONS_APP,
      isTranslocated: false,
      isWritable: true,
      applications: null,
      settle: 'manual',
    });

    connection.scenarios.appUpdate('readOnlyLocation');
    expect(await host.appLocation()).toEqual({
      path: MOCK_DOWNLOADED_APP,
      isTranslocated: true,
      isWritable: false,
      applications: MOCK_APPLICATIONS_APP,
      settle: 'move',
    });
    const running = async () =>
      (await client.call('instance.list', null)).filter(
        (view) => view.status.state.kind === 'running',
      ).length;
    const before = await running();
    expect(before).toBeGreaterThan(0);
    await expect(host.installUpdate()).rejects.toMatchObject({
      apiError: {
        code: 'update_location_read_only',
        params: { path: MOCK_DOWNLOADED_APP, applications: MOCK_APPLICATIONS_APP },
      },
    });
    expect(await running()).toBe(before);

    // Moving stops every account, reconnects, and leaves the app where it can update itself.
    await host.moveToApplications();
    await waitFor(() => expect(client.connectionState()).toBe('connected'));
    expect(await running()).toBe(0);
    expect(await host.appLocation()).toMatchObject({ isWritable: true, applications: null });
    await expect(host.moveToApplications()).rejects.toMatchObject({
      apiError: { code: 'invalid_request' },
    });
    await host.installUpdate();
    connection.dispose();
  });

  it('can fail to move the app, naming where it is', async () => {
    const { connection } = await connect();
    connection.scenarios.appUpdate('moveFails');
    const running = async () =>
      (await connection.client.call('instance.list', null)).filter(
        (view) => view.status.state.kind === 'running',
      ).length;
    const before = await running();
    await expect(connection.host.moveToApplications()).rejects.toMatchObject({
      apiError: { code: 'app_move_failed', params: { path: MOCK_DOWNLOADED_APP } },
    });
    expect(await running()).toBe(before);
    // Only the next move fails.
    await connection.host.moveToApplications();
    connection.dispose();
  });

  it('can require the update', async () => {
    const { connection } = await connect();
    connection.scenarios.appUpdate('required');
    const status = await connection.client.call('update.status', null);
    expect(status).toMatchObject({
      required: true,
      minimumVersion: nextVersion(__APP_VERSION__),
      latest: { version: nextVersion(__APP_VERSION__) },
    });
    connection.dispose();
  });
});
