// What a tab whose conversation went to Claude Desktop says once a phone goes on with it.
import { act, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { showChat } from '@/features/claudeChat/chatTestKit';
import { hostEndedOf, takeHostEnded } from '@/features/claudeChat/hosting/hostEnded';
import { useBackgroundRuns } from '@/features/sidebar/useBackgroundRuns';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { mockSessionId } from '@/ipc/mock/scripts/chatHistory';
import type { ChatHost, ChatRecord } from '@/ipc/types';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { HandedOverState } from './HandedOverState';
import { forgetPhone } from './phoneSince';

/** The one the mock's phone goes on with. */
const SESSION = mockSessionId(1);
const ON_PHONE = '這段對話正在手機上繼續';
const PHONE_OVER = '這段對話後來去了手機上';
const IN_DESKTOP = '這段對話正在桌面版繼續';
const work = sampleInstance('work');

/** The account's Claude Desktop is open, and a phone goes on with the conversation. */
async function connect(): Promise<MockConnection> {
  const connection = createMockConnection({ live: false, latency: 0, phoneChat: 'working' });
  await connection.desktopApp.open(ids.work);
  return connection;
}

function render(connection: MockConnection) {
  const store = useTerminalStore.getState();
  const id = store.openTab(work.instance.slot, 'claude', '/Users/me/Developer/app', {
    chat: true,
    resume: SESSION,
  });
  store.updateTab(id, {
    phase: 'exited',
    exitCode: 0,
    held: { kind: 'ended', reason: 'claude_desktop' },
  });
  const onContinue = vi.fn();
  const rendered = renderWithProviders(
    <HandedOverState
      view={work}
      tab={useTerminalStore.getState().tabs[id] as TerminalTab}
      isHanding={false}
      isChecking={false}
      onContinue={onContinue}
      onClose={() => {}}
    />,
    { connection },
  );
  return { id, onContinue, ...rendered };
}

async function phoneHost({ client }: MockConnection): Promise<ChatHost> {
  const hosts = await client.call('chatHost.list', {});
  const host = hosts.find(({ chat }) => chat?.session === SESSION);
  if (!host) throw new Error('no phone goes on with it');
  return host;
}

const names = () => screen.getAllByRole('button').map((button) => button.textContent);

afterEach(() => {
  forgetPhone(SESSION);
  for (const id of Object.keys(useTerminalStore.getState().tabs)) takeHostEnded(id);
  useTerminalStore.getState().closeAll();
  useChatStore.setState({ chats: {} });
});

describe('a conversation that went to Claude Desktop, and on to a phone', () => {
  it('says that it is on the phone, and takes it up here first', async () => {
    const { onContinue, user, unmount } = render(await connect());
    expect(await screen.findByRole('heading', { name: ON_PHONE })).toBeInTheDocument();
    expect(names()).toEqual(['在這裡繼續', '在桌面版開啟', '關閉']);
    const here = screen.getByRole('button', { name: '在這裡繼續' });
    expect(here).toHaveAttribute('data-variant', 'primary');
    await user.click(here);
    expect(onContinue).toHaveBeenCalledOnce();
    unmount();
  });

  it('hears a phone take it up, and end it, while the tab is on screen', async () => {
    const connection = await connect();
    const { client } = connection;
    const { id: host, revision } = await phoneHost(connection);
    const mark = (record: ChatRecord, now: number) =>
      client.call('chatHost.update', { host, record, revision: now });
    await mark({}, revision);
    const { unmount } = render(connection);
    expect(await screen.findByRole('heading', { name: IN_DESKTOP })).toBeInTheDocument();
    await act(() => mark({ madeFor: 'phone' }, revision + 1));
    expect(await screen.findByRole('heading', { name: ON_PHONE })).toBeInTheDocument();
    await act(() => client.call('chatHost.end', { host }));
    expect(await screen.findByRole('heading', { name: PHONE_OVER })).toBeInTheDocument();
    expect(names()).toEqual(['在這裡繼續', '在桌面版開啟', '關閉']);
    unmount();
  });

  it('knows it after the phone ended it while another tab was on screen', async () => {
    const connection = await connect();
    const List = () => <output>{useBackgroundRuns(ids.work).size}</output>;
    const list = renderWithProviders(<List />, { connection });
    await screen.findByText('1');
    list.unmount();
    const { id: host } = await phoneHost(connection);
    await connection.client.call('chatHost.end', { host });
    const { unmount } = render(connection);
    expect(await screen.findByRole('heading', { name: PHONE_OVER })).toBeInTheDocument();
    unmount();
  });

  it('is in Claude Desktop once it went there again', async () => {
    const connection = await connect();
    const { user, unmount } = render(connection);
    await screen.findByRole('heading', { name: ON_PHONE });
    const { id: host } = await phoneHost(connection);
    await act(() => connection.client.call('chatHost.end', { host }));
    await screen.findByRole('heading', { name: PHONE_OVER });
    await user.click(screen.getByRole('button', { name: '在桌面版開啟' }));
    expect(await screen.findByRole('heading', { name: IN_DESKTOP })).toBeInTheDocument();
    unmount();
  });

  it('counts no message as waiting here, and leaves no break to mark', async () => {
    const { id, unmount } = render(await connect());
    act(() =>
      showChat(id, { waiting: [{ id: 'next', text: 'and then', images: [], state: 'waiting' }] }),
    );
    expect(await screen.findByRole('heading', { name: ON_PHONE })).toBeInTheDocument();
    expect(screen.queryByText(/則訊息還在這裡/)).toBeNull();
    await waitFor(() => expect(hostEndedOf(id)).toBeNull());
    unmount();
  });
});
