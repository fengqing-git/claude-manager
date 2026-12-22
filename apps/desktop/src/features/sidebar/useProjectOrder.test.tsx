import { act, waitFor } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { DaemonClient } from '@/ipc/client';
import { apiError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import { workConversation } from '@/ipc/mock/conversationIndex';
import { queryKeys } from '@/ipc/queryKeys';
import type { ConversationIndex } from '@/ipc/types';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { forgetGivenOrders, type ProjectOrder, useProjectOrder } from './useProjectOrder';
import { useSidebarData } from './useSidebarData';

// Work's folders, the most recently used first.
const APP = '/Users/me/Developer/app';
const WEBSITE = '/Users/me/Developer/website';
const CLIENT = '/Users/me/Clients/acme/app';
const OWN = '/Users/me/Claude Manager/Work';
const LEGACY = '/Users/me/Developer/legacy-api';
// Folders without a conversation, which only the Shell opened there knows of.
const FRESH = '/Users/me/Developer/fresh';
const LATER = '/Users/me/Developer/later';

const work = sampleInstance('work');
const connect = () => createMockConnection({ live: false, latency: 0, sampleConversations: true });

let page: ReturnType<typeof renderWithProviders>;
let projects: ProjectOrder;
/** The folders as the list shows them. */
let shown: string[];
let buildAgain: () => void;

function List() {
  const { tree } = useSidebarData(work);
  projects = useProjectOrder(ids.work, tree, (project) => project.path);
  shown = projects.arranged(tree.projects).map((project) => project.key);
  return null;
}

/** The account's page, which is built again when the person comes back from another account. */
function Page() {
  const [build, setBuild] = useState(0);
  buildAgain = () => setBuild(build + 1);
  return <List key={build} />;
}

/** Shows the list, waits until it starts with `first`, and gives the folders after those. */
async function show(first = [APP, WEBSITE, CLIENT], connection = connect()): Promise<string[]> {
  shown = [];
  page = renderWithProviders(<Page />, { connection });
  await waitFor(() => expect(shown.slice(0, first.length)).toEqual(first));
  return shown.slice(first.length);
}

function openShell(folder: string): void {
  act(() => void useTerminalStore.getState().openTab(1, 'shell', folder));
}

/** Has `action` save an order, and waits until the list was read again. */
async function saved(action: () => void): Promise<void> {
  const reads = () =>
    page.queryClient.getQueryState(queryKeys.conversationIndex(ids.work))?.dataUpdateCount ?? 0;
  const before = reads();
  act(action);
  await waitFor(() => expect(reads()).toBeGreaterThan(before));
}

afterEach(() => {
  page.unmount();
  useTerminalStore.getState().closeAll();
  toastQueue.clear();
  forgetGivenOrders();
});

describe('the order the person gives the projects', () => {
  it('leaves a folder only tabs know of where it was put, and still moves later ones', async () => {
    const rest = await show();
    openShell(FRESH);
    expect(shown).toEqual([FRESH, APP, WEBSITE, CLIENT, ...rest]);
    await saved(() => projects.move(FRESH, 1));
    expect(shown).toEqual([APP, FRESH, WEBSITE, CLIENT, ...rest]);

    openShell(LATER);
    expect(shown).toEqual([LATER, APP, FRESH, WEBSITE, CLIENT, ...rest]);
    // A drag counts on screen which gap it drops in, and that gap is looked up here.
    expect(projects.order).toEqual(shown);
    act(() => projects.move(LATER, 2));
    expect(shown).toEqual([APP, FRESH, LATER, WEBSITE, CLIENT, ...rest]);
  });

  it('gives way to one from elsewhere, where such a folder keeps its neighbour', async () => {
    const rest = await show();
    openShell(FRESH);
    await saved(() => projects.move(FRESH, 1));
    const elsewhere = [WEBSITE, CLIENT, ...rest, APP];
    await act(() =>
      page.connection.client.call('conversations.arrangeProjects', {
        instance: ids.work,
        projects: elsewhere,
      }),
    );
    await waitFor(() => expect(shown).toEqual([...elsewhere, FRESH]));
  });

  it('is still there when the page of the account is built again, until it is reset', async () => {
    const rest = await show();
    openShell(FRESH);
    await saved(() => projects.move(FRESH, 1));
    act(() => buildAgain());
    expect(shown).toEqual([APP, FRESH, WEBSITE, CLIENT, ...rest]);
    act(() => projects.reset());
    expect(shown).toEqual([FRESH, APP, WEBSITE, CLIENT, ...rest]);
  });

  it('loses only the move the daemon refuses, not one made since', async () => {
    const connection = connect();
    const { client } = connection;
    const refuse: (() => void)[] = [];
    const call = client.call.bind(client);
    vi.spyOn(client, 'call').mockImplementation(((method, params) =>
      method === 'conversations.arrangeProjects'
        ? new Promise<never>((_, reject) => {
            refuse.push(() => reject(apiError('disconnected', 'gone')));
          })
        : call(method, params)) as DaemonClient['call']);
    const rest = await show([APP, WEBSITE, CLIENT], connection);
    act(() => projects.move(APP, 1));
    act(() => projects.move(CLIENT, -1));
    expect(shown).toEqual([WEBSITE, CLIENT, APP, ...rest]);
    await act(async () => refuse[0]?.());
    expect(shown).toEqual([WEBSITE, CLIENT, APP, ...rest]);
    await act(async () => refuse[1]?.());
    expect(shown).toEqual([APP, WEBSITE, CLIENT, ...rest]);
  });

  it('keeps the place of folders with no row, as all in them is pinned or hidden', async () => {
    const connection = connect();
    const { client } = connection;
    for (const session of [workConversation(11), workConversation(12)]) {
      await client.call('conversations.pin', { instance: ids.work, session, pinned: true });
    }
    const call = client.call.bind(client);
    vi.spyOn(client, 'call').mockImplementation((async (method, params) => {
      const answer: unknown = await call(method, params);
      if (method !== 'conversations.index') return answer;
      const index = answer as ConversationIndex;
      const conversations = index.conversations.map((conversation) =>
        conversation.project === CLIENT ? { ...conversation, isHeadless: true } : conversation,
      );
      return { ...index, conversations };
    }) as DaemonClient['call']);
    const rest = await show([APP, OWN, LEGACY], connection);
    await saved(() => projects.move(OWN, 1));
    const { projects: kept } = await client.call('conversations.index', { instance: ids.work });
    expect(kept.map(({ path }) => path)).toEqual([APP, WEBSITE, CLIENT, LEGACY, OWN, ...rest]);
  });
});
