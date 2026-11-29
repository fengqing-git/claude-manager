import { act, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { mayWorkIn } from '@/features/claudeChat/subSession/accountFolders';
import { createMockConnection } from '@/ipc/mock';
import { HOME, ids } from '@/ipc/mock/fixtures';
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
    // The account's shared folders are where a sub-session may work.
    await waitFor(() =>
      expect(mayWorkIn(slot, `${HOME}/Developer/app/src`, '/elsewhere')).toBe(true),
    );
    expect(mayWorkIn(slot, '/etc', '/elsewhere')).toBe(false);
    connection.dispose();
  });

  it('keep every account’s shared folders known while another account is on screen', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const views = await connection.client.call('instance.list', null);
    const work = views.find((view) => view.instance.id === ids.work) as InstanceView;
    const personal = views.find((view) => view.instance.id === ids.personal) as InstanceView;
    const { unmount } = renderWithProviders(<BackgroundSessions view={work} />, { connection });
    const notes = `${HOME}/Documents/notes/today`;
    await waitFor(() => expect(mayWorkIn(personal.instance.slot, notes, '/elsewhere')).toBe(true));
    expect(mayWorkIn(work.instance.slot, notes, '/elsewhere')).toBe(false);
    unmount();
    expect(mayWorkIn(work.instance.slot, `${HOME}/Developer/website`, '/elsewhere')).toBe(true);
    expect(mayWorkIn(personal.instance.slot, notes, '/elsewhere')).toBe(true);
    connection.dispose();
  });
});
