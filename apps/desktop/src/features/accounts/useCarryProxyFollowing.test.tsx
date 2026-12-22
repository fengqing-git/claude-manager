import { screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { getUiPreferences, setUiPreferences } from '@/app/uiPreferences';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { useInstances } from '@/ipc/queries';
import type { UpdateInstance } from '@/ipc/types';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useCarryProxyFollowing } from './useCarryProxyFollowing';

/** Says how many accounts the window has heard of, so a test knows the hook has seen them. */
function Carrier() {
  useCarryProxyFollowing();
  const { data: instances } = useInstances();
  return <output>{instances?.length ?? 0}</output>;
}

const ACCOUNTS = 4;
const heard = () =>
  waitFor(() => expect(screen.getByRole('status')).toHaveTextContent(`${ACCOUNTS}`));

/** What the window says about following, each answered by `answer`, or by the mock itself. */
function listen(connection: MockConnection, answer?: () => Promise<unknown>): UpdateInstance[] {
  const said: UpdateInstance[] = [];
  const original = connection.client.call.bind(connection.client);
  connection.client.call = ((method, params) => {
    const update = params as UpdateInstance;
    if (method !== 'instance.update' || update.patch.followProxyRegion === undefined) {
      return original(method, params);
    }
    said.push(update);
    return answer ? answer() : original(method, params);
  }) as typeof connection.client.call;
  return said;
}

const quiet = () => createMockConnection({ live: false, latency: 0 });
const settle = () => new Promise((resolve) => setTimeout(resolve, 50));

/** The same accounts again, as after the connection broke, or after any change to one. */
async function hearAgain({ client }: MockConnection) {
  await client.call('instance.update', { id: ids.personal, patch: { color: 'teal' } });
  await settle();
}

afterEach(() => setUiPreferences({ followProxyRegion: {} }));

describe('which accounts follow their proxy, kept in the window by older versions', () => {
  it.each([true, false])('is told once and then forgotten (%s)', async (record) => {
    const connection = quiet();
    const said = listen(connection);
    // Research has not said; Work has, and what the background service knows wins.
    setUiPreferences({ followProxyRegion: { [ids.research]: record, [ids.work]: true } });
    const { unmount } = renderWithProviders(<Carrier />, { connection });

    await waitFor(() => expect(getUiPreferences().followProxyRegion).toEqual({}));
    expect(said).toEqual([{ id: ids.research, patch: { followProxyRegion: record } }]);
    const { instance } = await connection.client.call('instance.get', { instance: ids.research });
    expect(instance.followProxyRegion).toBe(record);

    connection.scenarios.dropConnection(1);
    await settle();
    await hearAgain(connection);
    expect(said).toHaveLength(1);
    unmount();
  });

  it('says nothing about an account it has no record of', async () => {
    const connection = quiet();
    const said = listen(connection);
    const { unmount } = renderWithProviders(<Carrier />, { connection });
    await heard();
    await hearAgain(connection);
    expect(said).toEqual([]);
    unmount();
  });

  it('keeps the record until it was heard, and says it again', async () => {
    const connection = quiet();
    let isBroken = true;
    const original = connection.client.call.bind(connection.client);
    const said = listen(connection, () =>
      isBroken
        ? Promise.reject(new Error('the connection broke'))
        : original('instance.update', {
            id: ids.research,
            patch: { followProxyRegion: true },
          }),
    );
    setUiPreferences({ followProxyRegion: { [ids.research]: true } });
    const { unmount } = renderWithProviders(<Carrier />, { connection });
    await waitFor(() => expect(said).toHaveLength(1));
    await settle();
    expect(getUiPreferences().followProxyRegion).toEqual({ [ids.research]: true });

    isBroken = false;
    await hearAgain(connection);
    await waitFor(() => expect(getUiPreferences().followProxyRegion).toEqual({}));
    expect(said).toHaveLength(2);
    unmount();
  });

  it('keeps the record while the background service doesn’t know of it, without insisting', async () => {
    const connection = quiet();
    // An older one leaves out what it doesn't know, and answers with the account as it was.
    const said = listen(connection, () => Promise.resolve(sampleInstance('research')));
    setUiPreferences({ followProxyRegion: { [ids.research]: true } });
    const { unmount } = renderWithProviders(<Carrier />, { connection });
    await waitFor(() => expect(said).toHaveLength(1));
    await hearAgain(connection);
    await hearAgain(connection);
    expect(said).toHaveLength(1);
    expect(getUiPreferences().followProxyRegion).toEqual({ [ids.research]: true });
    unmount();
  });
});
