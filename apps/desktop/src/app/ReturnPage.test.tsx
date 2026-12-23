import { act, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { resetChatHosts } from '@/features/terminal/chatHosts';
import { resetHostRecords } from '@/features/terminal/hostRecord';
import { resetHostRestore } from '@/features/terminal/hostRestore';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useHeldTabs } from '@/features/terminal/useHeldTabs';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { APP as CWD } from '@/ipc/mock/chats/tabTestKit';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import {
  dropOpeningPlace,
  hasLastPlaceFailed,
  keepLastPlace,
  type LastPlace,
  lastPlace,
  settleLastPlace,
} from './lastPlace';
import { ReturnPage } from './ReturnPage';

const work = sampleInstance('work').instance;
const stopped = sampleInstance('research');

/** A busy machine takes its time. */
const LONG = { timeout: 4000 };

let dispose = () => {};

/** The background service kept two conversations of Work, the first of them on screen last. */
async function service(): Promise<MockConnection> {
  const connection = createMockConnection({ live: false, latency: 0 });
  for (const [order, id] of ['first', 'second'].entries()) {
    const record = { v: 1, tab: { id, order, title: id, isActive: order === 0 } };
    await connection.client.call('chatHost.create', { instance: work.id, cwd: CWD, record });
  }
  return connection;
}

function Opened() {
  useHeldTabs();
  return <ReturnPage />;
}

/** Opens the app, closed at `place`. */
async function reopen(place: LastPlace, connection?: MockConnection) {
  keepLastPlace(place);
  settleLastPlace();
  const used = connection ?? (await service());
  const call = vi.spyOn(used.client, 'call');
  const page = renderWithProviders(<Opened />, {
    connection: used,
    path: '/',
    route: '/',
    pages: { '/accounts': () => null, '/accounts/$slot': () => null, '/team': () => null },
  });
  dispose = page.unmount;
  const path = () => page.router.state.location.pathname;
  return {
    ...page,
    path,
    goesTo: (pathname: string) => waitFor(() => expect(path()).toBe(pathname), LONG),
    called: () => call.mock.calls.map(([method]) => method),
  };
}

const shown = (slot: number) => useTerminalStore.getState().active[slot] ?? null;

/** The answer to `method` waits until it is let through. */
function holdBack(connection: MockConnection, method: string): () => void {
  const call = connection.client.call.bind(connection.client);
  let letThrough = () => {};
  const isLet = new Promise<void>((resolve) => {
    letThrough = resolve;
  });
  vi.spyOn(connection.client, 'call').mockImplementation(async (name, params) => {
    if (name === method) await isLet;
    return call(name, params as never);
  });
  return letThrough;
}

afterEach(() => {
  dispose();
  dispose = () => {};
  dropOpeningPlace();
  localStorage.clear();
  useTerminalStore.getState().closeAll();
  resetHostRestore();
  resetHostRecords();
  resetChatHosts();
  vi.restoreAllMocks();
});

describe('opening the app again', () => {
  it('goes back to the account and the tab that was on screen', async () => {
    const { goesTo } = await reopen({ account: work.id, tab: 'second' });
    await goesTo(`/accounts/${work.slot}`);
    expect(shown(work.slot)).toBe('second');
  });

  it('takes the place away before it goes back there, where the page may end', async () => {
    const connection = await service();
    const letThrough = holdBack(connection, 'chatHost.list');
    const place = { account: work.id, tab: 'second' };
    const { router } = await reopen(place, connection);
    await waitFor(() => expect(screen.queryByRole('heading', { name: '帳號' })).toBeNull());
    expect(lastPlace()).toEqual(place);
    const onTheWay: unknown[] = [];
    router.history.subscribe(({ location }) =>
      onTheWay.push([location.pathname, lastPlace(), hasLastPlaceFailed()]),
    );
    letThrough();
    const expected = [[`/accounts/${work.slot}`, null, true]];
    await waitFor(() => expect(onTheWay).toEqual(expected), LONG);
  });

  it('goes back to a stopped account, and starts nothing', async () => {
    expect(stopped.status.state.kind).toBe('stopped');
    const { goesTo, called } = await reopen({ account: stopped.instance.id, tab: null });
    await goesTo(`/accounts/${stopped.instance.slot}`);
    expect(called()).not.toContain('instance.start');
  });

  it.each([
    ['the account', { account: '0192f7a0-0000-7000-8000-0000000000ff', tab: null }],
    ['the tab', { account: ids.work, tab: 'closed since' }],
    ['the account that had the tab', { account: ids.personal, tab: 'second' }],
  ])('goes to every account’s page with %s gone', async (_, place) => {
    const { goesTo } = await reopen(place);
    await goesTo('/accounts');
    expect(shown(work.slot)).toBe('first');
  });

  it('leaves whoever goes elsewhere first where they are', async () => {
    const connection = await service();
    const letThrough = holdBack(connection, 'chatHost.list');
    const { router, path, goesTo } = await reopen({ account: work.id, tab: 'second' }, connection);
    await waitFor(() => expect(screen.queryByRole('heading', { name: '帳號' })).toBeNull());
    // The page is still there while the next one opens, and in that moment the tab comes back.
    await act(async () => {
      router.history.push('/team');
      useTerminalStore.getState().restoreTabs(work.slot, [tab('second')], null);
    });
    await goesTo('/team');
    letThrough();
    await act(() => new Promise((resolve) => setTimeout(resolve, 50)));
    expect(path()).toBe('/team');
  });

  it('does not keep the person waiting for the tabs', async () => {
    const connection = await service();
    const letThrough = holdBack(connection, 'chatHost.list');
    const { goesTo } = await reopen({ account: work.id, tab: 'second' }, connection);
    await goesTo(`/accounts/${work.slot}`);
    expect(shown(work.slot)).toBeNull();
    letThrough();
    await waitFor(() => expect(shown(work.slot)).toBe('first'));
  });

  it('says what every account’s page says while the background service is not there', async () => {
    const connection = await service();
    connection.scenarios.dropConnection(300);
    const { path, goesTo } = await reopen({ account: work.id, tab: 'second' }, connection);
    expect(await screen.findByRole('heading', { name: '帳號' })).toBeInTheDocument();
    expect(path()).toBe('/');
    await goesTo(`/accounts/${work.slot}`);
    expect(shown(work.slot)).toBe('second');
  });
});

function tab(id: string) {
  return {
    id,
    slot: work.slot,
    kind: 'claude' as const,
    cwd: CWD,
    chat: true,
    title: id,
    phase: 'ready' as const,
    exitCode: null,
    endedByStop: false,
    error: null,
  };
}
