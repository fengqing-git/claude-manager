import { screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { INITIAL_CHAT } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { holdChatHost, resetChatHosts } from '@/features/terminal/chatHosts';
import type { MethodName } from '@/ipc/methods';
import { createMockConnection } from '@/ipc/mock';
import type { ChatHost, ChatHostPhone } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { PhoneTerminalChip } from './PhoneTerminalChip';
import { takeHosts, usePhonesAtTerminals } from './phonesAtTerminal';

type Call = (method: MethodName, params: unknown) => Promise<unknown>;

const TAB = 'tab';
const HOST = 'h1';

function host(phones: ChatHostPhone[]): ChatHost {
  return {
    id: HOST,
    instance: 'work',
    cwd: '/Users/me/app',
    record: {},
    revision: 1,
    appVersion: '0.1.60',
    state: { kind: 'live' },
    terminal: null,
    bridge: null,
    engine: 'daemon',
    chat: null,
    ...(phones.length > 0 ? { phoneTerminals: phones } : {}),
  };
}

/** The tab bar's capsule for a tab showing `pane`, with `phones` at its terminal. */
async function setup(pane: 'chat' | 'terminal', phones: (id: string) => ChatHostPhone[]) {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.phoneRemote('connected');
  const status = await connection.client.call('remote.status', null);
  const phone = status.phones[0]?.id ?? '';
  const original = connection.client.call.bind(connection.client) as Call;
  const calls: { method: MethodName; params: unknown }[] = [];
  vi.spyOn(connection.client, 'call').mockImplementation((async (method, params) => {
    calls.push({ method, params });
    return original(method, params);
  }) as typeof connection.client.call);
  useChatStore.setState({ chats: { [TAB]: { ...INITIAL_CHAT, phase: 'active', pane } } });
  const seen = host(phones(phone));
  holdChatHost(TAB, seen, connection.client);
  takeHosts([seen]);
  const rendered = renderWithProviders(
    <>
      <p>bar</p>
      <PhoneTerminalChip tabId={TAB} />
    </>,
    { connection },
  );
  await screen.findByText('bar');
  return { ...rendered, phone, calls };
}

describe('the tab bar’s capsule for phones at the terminal', () => {
  beforeEach(() => {
    toastQueue.clear();
    resetChatHosts();
    usePhonesAtTerminals.setState({ byHost: {} });
  });

  it('stays away from the terminal view, which says it over the terminal', async () => {
    const { unmount } = await setup('terminal', (phone) => [{ phone, name: 'Zoe 的 iPhone' }]);
    expect(screen.queryByRole('button', { name: /正在使用終端機/ })).toBeNull();
    unmount();
  });

  it('stays away while no phone has the terminal open', async () => {
    const { unmount } = await setup('chat', () => []);
    expect(screen.queryByRole('button', { name: /正在使用終端機/ })).toBeNull();
    unmount();
  });

  it('names the phone, and counts several', async () => {
    const one = await setup('chat', (phone) => [{ phone, name: 'Zoe 的 iPhone' }]);
    expect(screen.getByRole('button', { name: '「Zoe 的 iPhone」正在使用終端機' })).toBeVisible();
    one.unmount();
    const two = await setup('chat', (phone) => [
      { phone, name: 'Zoe 的 iPhone' },
      { phone: 'p2', name: 'Pixel' },
    ]);
    expect(screen.getByRole('button', { name: '2 支手機正在使用終端機' })).toBeVisible();
    two.unmount();
  });

  it('opens what each phone does there, and sends one away', async () => {
    const { user, phone, calls, unmount } = await setup('chat', (id) => [
      { phone: id, name: 'Zoe 的 iPhone', typedAt: new Date().toISOString() },
    ]);
    await user.click(screen.getByRole('button', { name: '「Zoe 的 iPhone」正在使用終端機' }));
    const list = await screen.findByRole('dialog', { name: '正在使用這個終端機的手機' });
    expect(within(list).getByText('剛從「Zoe 的 iPhone」輸入')).toBeInTheDocument();
    await user.click(
      within(list).getByRole('button', { name: '中斷「Zoe 的 iPhone」與這個終端機的連線' }),
    );
    await waitFor(() =>
      expect(calls).toContainEqual({
        method: 'remote.phoneTerminalEnd',
        params: { phone, host: HOST },
      }),
    );
    expect(await screen.findByText('「Zoe 的 iPhone」已離開這個終端機')).toBeInTheDocument();
    unmount();
  });

  it('turns the phone’s terminal switch off from the list', async () => {
    const { user, phone, calls, unmount } = await setup('chat', (id) => [
      { phone: id, name: 'Zoe 的 iPhone' },
    ]);
    await user.click(screen.getByRole('button', { name: '「Zoe 的 iPhone」正在使用終端機' }));
    const list = await screen.findByRole('dialog', { name: '正在使用這個終端機的手機' });
    expect(within(list).getByText('「Zoe 的 iPhone」也在看這個終端機')).toBeInTheDocument();
    await user.click(
      within(list).getByRole('button', { name: '不再允許「Zoe 的 iPhone」使用終端機' }),
    );
    await waitFor(() =>
      expect(calls).toContainEqual({
        method: 'remote.phoneSet',
        params: { phone, canUseTerminal: false },
      }),
    );
    unmount();
  });
});
