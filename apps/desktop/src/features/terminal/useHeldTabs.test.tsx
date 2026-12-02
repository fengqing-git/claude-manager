import { waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { APP as CWD } from '@/ipc/mock/chats/tabTestKit';
import { ids } from '@/ipc/mock/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { chatHostOf, resetChatHosts } from './chatHosts';
import { resetHostRecords } from './hostRecord';
import { onHostRestored, resetHostRestore } from './hostRestore';
import { useTerminalStore } from './terminalStore';
import { useHeldTabs } from './useHeldTabs';

function Probe() {
  useHeldTabs();
  return null;
}

afterEach(() => {
  useTerminalStore.getState().closeAll();
  resetHostRestore();
  resetHostRecords();
  resetChatHosts();
});

describe('the window and the chats the background service holds', () => {
  it('puts them back once connected, and follows what it says about their hosts', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const record = { v: 1, tab: { id: 'tab-kept', order: 0, title: 'app', isActive: true } };
    const host = await connection.client.call('chatHost.create', {
      instance: ids.work,
      cwd: CWD,
      record,
    });
    const heard: string[] = [];
    const stop = onHostRestored((tabId) => heard.push(tabId));
    const { unmount } = renderWithProviders(<Probe />, { connection });
    await waitFor(() =>
      expect(useTerminalStore.getState().tabs['tab-kept']).toMatchObject({
        kind: 'claude',
        chat: true,
        cwd: CWD,
      }),
    );
    expect(heard).toEqual(['tab-kept']);
    expect(chatHostOf('tab-kept')?.id).toBe(host.id);
    await connection.client.call('chatHost.update', {
      host: host.id,
      record: { ...record, chat: { draft: 'from another window' } },
      revision: host.revision,
    });
    await waitFor(() =>
      expect(chatHostOf('tab-kept')?.record.chat).toEqual({ draft: 'from another window' }),
    );
    stop();
    unmount();
  });
});
