import { act, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { HOME } from '@/ipc/mock/fixtures';
import type { InstanceView } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { BackgroundSessions } from './BackgroundSessions';
import { useTerminalStore } from './terminalStore';

vi.mock('./TerminalView', () => ({
  TerminalView: ({ tab }: { tab: { id: string } }) => <div data-testid={`started-${tab.id}`} />,
}));

const store = () => useTerminalStore.getState();

afterEach(() => store().closeAll());

describe('sessions opened out of sight', () => {
  it('start unseen while they connect, and only those', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const views = await connection.client.call('instance.list', null);
    const view = views[0] as InstanceView;
    const { slot } = view.instance;
    const shown = store().openTab(slot, 'claude', `${HOME}/Developer/app`, { chat: true });
    const hidden = store().openTab(slot, 'claude', `${HOME}/Developer/app`, {
      chat: true,
      parent: shown,
      isBackground: true,
    });
    renderWithProviders(<BackgroundSessions view={view} />, { connection });
    expect(await screen.findByTestId(`started-${hidden}`)).toBeInTheDocument();
    expect(screen.queryByTestId(`started-${shown}`)).toBeNull();
    // Once its session is under way it needs no stand-in.
    act(() => store().updateTab(hidden, { phase: 'starting' }));
    expect(screen.queryByTestId(`started-${hidden}`)).toBeNull();
    connection.dispose();
  });
});
