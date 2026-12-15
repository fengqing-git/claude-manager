import { act, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { pluginKeys, useInstalledPlugins } from '@/features/plugins/installed/usePlugins';
import { createMockConnection } from '@/ipc/mock';
import { pluginIdOf } from '@/ipc/mock/pluginIds';
import type { DaemonEvent, InstalledPlugins } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { usePluginOpenRequests } from './useOpenRequests';

/** Installed in the mock, on and running, with one page in the sidebar: `main`. */
const RADAR = pluginIdOf('quota-radar');

function Requests() {
  useInstalledPlugins();
  usePluginOpenRequests();
  return null;
}

/** Heard requests, once the installed plugins are known; `ask` sends one as the plugin. */
async function setup() {
  const connection = createMockConnection({ live: false, latency: 0 });
  const listeners = new Set<(event: DaemonEvent) => void>();
  const subscribe = connection.client.subscribe;
  connection.client.subscribe = (listener) => {
    listeners.add(listener);
    const stop = subscribe(listener);
    return () => {
      listeners.delete(listener);
      stop();
    };
  };
  const view = renderWithProviders(<Requests />, { connection });
  await waitFor(() => expect(view.queryClient.getQueryData(pluginKeys.list)).toBeDefined());
  const ask = (page: string) =>
    act(() => {
      for (const listener of listeners)
        listener({ event: 'plugin.uiOpen', data: { plugin: RADAR, page } });
    });
  return { ...view, ask };
}

describe('a plugin asking to show one of its pages', () => {
  it('gets its sidebar page shown', async () => {
    const { router, ask } = await setup();
    ask('main');
    await waitFor(() => expect(router.state.location.pathname).toBe('/plugins/quota-radar/main'));
  });

  it('leaves a toolbar page for the person to open', async () => {
    const { router, queryClient, ask } = await setup();
    act(() =>
      queryClient.setQueryData<InstalledPlugins>(pluginKeys.list, (list) =>
        list
          ? {
              ...list,
              plugins: list.plugins.map((plugin) =>
                plugin.id === RADAR
                  ? {
                      ...plugin,
                      placements: [
                        { id: 'today', place: 'toolbar', entry: 'ui/today.html', title: 'Today' },
                      ],
                    }
                  : plugin,
              ),
            }
          : list,
      ),
    );
    ask('today');
    await act(async () => {});
    expect(router.state.location.pathname).toBe('/');
  });
});
