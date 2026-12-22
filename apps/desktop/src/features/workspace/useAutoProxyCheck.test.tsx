import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { act, render } from '@testing-library/react';
import type { ReactNode } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useDaemon } from '@/ipc/DaemonProvider';
import { type ProxyReport, rememberReport } from '@/ipc/proxyChecks';
import { CHECK_EVERY_MS, RETRY_AFTER_MS, useAutoProxyCheck } from './useAutoProxyCheck';

vi.mock('@/ipc/DaemonProvider', () => ({ useDaemon: vi.fn() }));

const PROXY = 'proxy-1';
const CHECK = { exitIp: '203.0.113.7', country: 'JP', latencyMs: 84, location: null };

function Watcher({ proxyId, isRunning }: { proxyId: string | null; isRunning: boolean }) {
  useAutoProxyCheck(proxyId, isRunning);
  return null;
}

function report(age: number, state: ProxyReport['state'] = 'healthy'): ProxyReport {
  return {
    state,
    exitIp: null,
    country: null,
    latencyMs: 84,
    checkedAt: new Date(Date.now() - age).toISOString(),
    error: null,
  };
}

describe('useAutoProxyCheck', () => {
  const call = vi.fn();
  let queries: QueryClient;
  const show = (ui: ReactNode) =>
    render(<QueryClientProvider client={queries}>{ui}</QueryClientProvider>);
  const advance = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
  const setHidden = (isHidden: boolean) => {
    vi.spyOn(document, 'visibilityState', 'get').mockReturnValue(isHidden ? 'hidden' : 'visible');
    document.dispatchEvent(new Event('visibilitychange'));
  };

  beforeEach(() => {
    vi.useFakeTimers();
    call.mockReset();
    call.mockResolvedValue(CHECK);
    vi.mocked(useDaemon).mockReturnValue({ call } as never);
    queries = new QueryClient();
  });

  afterEach(() => {
    vi.restoreAllMocks();
    vi.useRealTimers();
  });

  it('tests right away when nothing is known', async () => {
    show(<Watcher proxyId={PROXY} isRunning />);
    await advance(0);
    expect(call).toHaveBeenCalledWith('proxy.recheck', { id: PROXY });
  });

  it('then tests again every five minutes', async () => {
    show(<Watcher proxyId={PROXY} isRunning />);
    await advance(0);
    await advance(CHECK_EVERY_MS - 1000);
    expect(call).toHaveBeenCalledTimes(1);
    await advance(1000);
    expect(call).toHaveBeenCalledTimes(2);
  });

  it('counts a recent test, so it does not repeat one', async () => {
    rememberReport(queries, PROXY, report(CHECK_EVERY_MS - 60_000));
    show(<Watcher proxyId={PROXY} isRunning />);
    await advance(30_000);
    expect(call).not.toHaveBeenCalled();
    await advance(30_000);
    expect(call).toHaveBeenCalledTimes(1);
  });

  it('looks again sooner after a failed test', async () => {
    rememberReport(queries, PROXY, report(0, 'down'));
    show(<Watcher proxyId={PROXY} isRunning />);
    await advance(RETRY_AFTER_MS);
    expect(call).toHaveBeenCalledTimes(1);
  });

  it('does nothing for a stopped account or without a proxy', async () => {
    show(<Watcher proxyId={PROXY} isRunning={false} />);
    show(<Watcher proxyId={null} isRunning />);
    await advance(CHECK_EVERY_MS * 2);
    expect(call).not.toHaveBeenCalled();
  });

  it('stops when the account stops', async () => {
    const view = show(<Watcher proxyId={PROXY} isRunning />);
    await advance(0);
    view.rerender(
      <QueryClientProvider client={queries}>
        <Watcher proxyId={PROXY} isRunning={false} />
      </QueryClientProvider>,
    );
    await advance(CHECK_EVERY_MS * 2);
    expect(call).toHaveBeenCalledTimes(1);
  });

  it('pauses while the window is hidden and catches up when it returns', async () => {
    show(<Watcher proxyId={PROXY} isRunning />);
    await advance(0);
    setHidden(true);
    await advance(CHECK_EVERY_MS * 3);
    expect(call).toHaveBeenCalledTimes(1);
    setHidden(false);
    await advance(0);
    expect(call).toHaveBeenCalledTimes(2);
  });

  it('stays quiet and keeps a slow pace when asking fails', async () => {
    call.mockRejectedValue(new Error('lost the connection'));
    show(<Watcher proxyId={PROXY} isRunning />);
    await advance(0);
    expect(call).toHaveBeenCalledTimes(1);
    await advance(RETRY_AFTER_MS - 1000);
    expect(call).toHaveBeenCalledTimes(1);
    await advance(1000);
    expect(call).toHaveBeenCalledTimes(2);
  });
});
