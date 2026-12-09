import { act, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MethodName } from '@/ipc/methods';
import { createMockConnection } from '@/ipc/mock';
import type { ChatHost, ChatHostPhone } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { TYPED_SHOWS_MS } from './PhoneTerminalActions';
import { PhoneTerminalBar } from './PhoneTerminalBar';
import { applyPhoneTerminalEvent, takeHosts, usePhonesAtTerminals } from './phonesAtTerminal';

type Call = (method: MethodName, params: unknown) => Promise<unknown>;

const HOST = 'h1';

function host(id: string, phones: ChatHostPhone[], kind: 'live' | 'ended' = 'live'): ChatHost {
  return {
    id,
    instance: 'work',
    cwd: '/Users/me/app',
    record: {},
    revision: 1,
    appVersion: '0.1.60',
    state: kind === 'live' ? { kind } : { kind, endedBy: 'exited' },
    terminal: null,
    bridge: null,
    engine: 'daemon',
    chat: null,
    ...(phones.length > 0 ? { phoneTerminals: phones } : {}),
  };
}

/** The bar over host `h1`, with Zoe's iPhone of the mock at it, and the calls it made. */
async function setup(typedAt?: string) {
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
  takeHosts([host(HOST, [{ phone, name: 'Zoe 的 iPhone', ...(typedAt ? { typedAt } : {}) }])]);
  const rendered = renderWithProviders(<PhoneTerminalBar host={HOST} />, { connection });
  await screen.findByRole('region', { name: '正在使用這個終端機的手機' });
  return { ...rendered, phone, calls };
}

describe('phones at a conversation’s terminal', () => {
  beforeEach(() => {
    toastQueue.clear();
    usePhonesAtTerminals.setState({ byHost: {} });
  });
  afterEach(() => vi.useRealTimers());

  it('says nothing while no phone has the terminal open', async () => {
    takeHosts([host('other', [{ phone: 'p1', name: 'Zoe 的 iPhone' }])]);
    const { unmount } = renderWithProviders(
      <>
        <p>tab</p>
        <PhoneTerminalBar host={HOST} />
        <PhoneTerminalBar host={null} />
      </>,
    );
    expect(await screen.findByText('tab')).toBeInTheDocument();
    expect(screen.queryByRole('region')).toBeNull();
    unmount();
  });

  it('names the phone looking on, in a region of its own that a screen reader hears', async () => {
    const { unmount } = await setup();
    const region = screen.getByRole('region', { name: '正在使用這個終端機的手機' });
    expect(region).toHaveTextContent('「Zoe 的 iPhone」也在看這個終端機');
    expect(screen.getByRole('status')).toHaveTextContent('「Zoe 的 iPhone」也在看這個終端機');
    unmount();
  });

  it('says the phone just typed for ten seconds after its last key', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const { unmount } = await setup(new Date(Date.now() - 2_000).toISOString());
    expect(screen.getByText('剛從「Zoe 的 iPhone」輸入')).toBeInTheDocument();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(TYPED_SHOWS_MS - 2_000 + 50);
    });
    expect(screen.getByText('「Zoe 的 iPhone」也在看這個終端機')).toBeInTheDocument();
    unmount();
  });

  it('sends the phone away from this terminal at a press', async () => {
    const { user, phone, calls, unmount } = await setup();
    await user.click(
      screen.getByRole('button', { name: '中斷「Zoe 的 iPhone」與這個終端機的連線' }),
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

  it('stops the phone coming back by turning its switch off', async () => {
    const { user, phone, calls, unmount } = await setup();
    await user.click(screen.getByRole('button', { name: '不再允許「Zoe 的 iPhone」使用終端機' }));
    await waitFor(() =>
      expect(calls).toContainEqual({
        method: 'remote.phoneSet',
        params: { phone, canUseTerminal: false },
      }),
    );
    expect(await screen.findByText('已關掉「Zoe 的 iPhone」的終端機')).toBeInTheDocument();
    expect(
      screen.getByText('要再讓它使用，到「設定 › 手機」打開「使用終端機」。'),
    ).toBeInTheDocument();
    unmount();
  });

  it('follows what the background service says about each host', () => {
    const zoe = { phone: 'p1', name: 'Zoe 的 iPhone' };
    const pixel = { phone: 'p2', name: 'Pixel' };
    takeHosts([host('a', [zoe]), host('b', []), host('c', [pixel], 'ended')]);
    expect(usePhonesAtTerminals.getState().byHost).toEqual({ a: [zoe] });

    applyPhoneTerminalEvent({ event: 'chatHost.changed', data: host('b', [zoe, pixel]) });
    expect(usePhonesAtTerminals.getState().byHost.b).toEqual([zoe, pixel]);
    applyPhoneTerminalEvent({ event: 'chatHost.changed', data: host('a', []) });
    expect(usePhonesAtTerminals.getState().byHost.a).toBeUndefined();
    applyPhoneTerminalEvent({ event: 'chatHost.changed', data: host('b', [zoe], 'ended') });
    expect(usePhonesAtTerminals.getState().byHost.b).toBeUndefined();
    takeHosts([host('d', [pixel])]);
    applyPhoneTerminalEvent({ event: 'chatHost.removed', data: { id: 'd' } });
    expect(usePhonesAtTerminals.getState().byHost).toEqual({});
  });
});
