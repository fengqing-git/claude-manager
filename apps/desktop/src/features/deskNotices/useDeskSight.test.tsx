import { act, fireEvent, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { setCrewShown } from '@/features/crew/attention/crewSight';
import { LinkedWindowProvider } from '@/features/linkedWindow/linkedWindow';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { LinkedWindowInfo } from '@/ipc/client';
import { createMockConnection } from '@/ipc/mock';
import { workConversation } from '@/ipc/mock/conversationIndex';
import { mockLinkedWindow } from '@/ipc/mock/linkedWindow';
import { queryKeys } from '@/ipc/queryKeys';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { SETTLE_MS } from './sightReporter';
import { useDeskSight } from './useDeskSight';

const FIRST = workConversation(5);
const SECOND = workConversation(6);
const AWAY = { window: 'main' };
const FRONT = { ...AWAY, isFront: true };
const showing = (session: string) => ({
  ...FRONT,
  chats: [{ instance: ids.work, session }],
});

function Watcher() {
  useDeskSight();
  return null;
}

const inFront = (is: boolean) => vi.spyOn(document, 'hasFocus').mockReturnValue(is);
const openTab = (resume: string) =>
  useTerminalStore.getState().openTab(1, 'claude', '/work', { chat: true, resume });

let dispose = () => {};

function open(path: string, linked: LinkedWindowInfo | null = null) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const call = vi.spyOn(connection.client, 'call');
  const view = renderWithProviders(
    <LinkedWindowProvider value={linked}>
      <Watcher />
    </LinkedWindowProvider>,
    { connection, path },
  );
  dispose = view.unmount;
  const told = () =>
    call.mock.calls.flatMap(([method, params]) =>
      method === 'deskNotice.setSight' ? [params] : [],
    );
  const says = (sight: object) => waitFor(() => expect(told().at(-1)).toEqual(sight));
  return { ...view, told, says };
}

beforeEach(() => {
  inFront(true);
});

afterEach(() => {
  dispose();
  dispose = () => {};
  useTerminalStore.getState().closeAll();
  setCrewShown(null);
  vi.restoreAllMocks();
});

describe('what the main window says is in sight', () => {
  it('is the conversation of the tab on screen, on its account’s page only', async () => {
    const first = openTab(FIRST);
    openTab(SECOND);
    const { router, says } = open('/accounts/1');
    await says(showing(SECOND));
    act(() => useTerminalStore.getState().activateTab(1, first));
    await says(showing(FIRST));
    act(() => router.history.push('/accounts'));
    await says(FRONT);
  });

  it('is the project of 協作’s page, and the goal it shows', async () => {
    const { router, says } = open('/team?project=p1&tab=chat&goal=g1');
    act(() => setCrewShown('p1'));
    await says({ ...FRONT, project: 'p1', goal: 'g1' });
    act(() => router.history.push('/team?project=p1&tab=lineup'));
    await says({ ...FRONT, project: 'p1' });
    act(() => setCrewShown(null));
    await says(FRONT);
  });

  it('is nothing while another app is in front', async () => {
    openTab(FIRST);
    const { says } = open('/accounts/1');
    await says(showing(FIRST));
    inFront(false);
    fireEvent(window, new Event('blur'));
    await says(AWAY);
    inFront(true);
    fireEvent(window, new Event('focus'));
    await says(showing(FIRST));
  });

  it('is said again after the connection was lost, and is nothing once the page goes', async () => {
    openTab(FIRST);
    const { connection, says, told, unmount } = open('/accounts/1');
    await says(showing(FIRST));
    const before = told().length;
    act(() => connection.chatHosts.breakConnection(0));
    await waitFor(() => expect(told().length).toBeGreaterThan(before));
    expect(told().at(-1)).toEqual(showing(FIRST));
    unmount();
    await says(AWAY);
  });

  it('is never said by a linked window, which shows another computer', async () => {
    openTab(FIRST);
    const { queryClient, told } = open('/accounts/1', mockLinkedWindow('Ada'));
    await waitFor(() => expect(queryClient.getQueryData(queryKeys.instances)).toBeDefined());
    await new Promise((resolve) => setTimeout(resolve, SETTLE_MS * 2));
    expect(told()).toEqual([]);
  });
});
