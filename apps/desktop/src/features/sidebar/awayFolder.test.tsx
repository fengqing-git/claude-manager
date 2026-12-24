// A conversation whose folder is shared, but not there now: the list says what is wrong with the
// folder, not that nobody shared it.
import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { TerminalArea } from '@/features/terminal/TerminalArea';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { useFolders } from '@/ipc/queries';
import type { ConversationIndex, FolderView } from '@/ipc/types';
import { ids, pretendPlatform, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { useAwayFolder } from './awayFolder';
import { useSidebarStore } from './sidebarStore';

vi.mock('@/features/terminal/TabContent', () => ({ TabContent: () => null }));
vi.mock('@/features/terminal/BackgroundSessions', () => ({ BackgroundSessions: () => null }));

/** The first look at the whole area loads a lot. */
const SLOW = { timeout: 10_000 };
const WEBSITE = '/Users/me/Developer/website';
/** Shared with the account in the samples, its disk away. */
const OLD_SITE = '/Volumes/Archive/old-site';

/** What the background service answers, changed by `patch` on its way here. */
function answering(patch: (method: string, answer: unknown) => unknown): MockConnection {
  const connection = createMockConnection({ live: false, latency: 0, sampleConversations: true });
  const { client } = connection;
  const call = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    return patch(method, await call(method, params as never)) as never;
  });
  return connection;
}

/** The account's list, with the conversations of one of its folders in `path` instead. */
async function show(path: string) {
  const connection = answering((method, answer) => {
    if (method !== 'conversations.index') return answer;
    const index = answer as ConversationIndex;
    const moved = (was: string) => (was === WEBSITE ? path : was);
    return {
      ...index,
      projects: index.projects.map((project) => ({
        ...project,
        path: moved(project.path),
        isLinuxOnly: project.path === WEBSITE,
      })),
      conversations: index.conversations.map((each) => ({
        ...each,
        project: moved(each.project),
        cwd: moved(each.cwd),
      })),
    };
  });
  const view = renderWithProviders(<TerminalArea view={sampleInstance('work')} />, { connection });
  const list = await screen.findByRole('treegrid', { name: '對話列表' }, SLOW);
  return { ...view, list, copied: vi.spyOn(connection.host, 'copyText') };
}

afterEach(() => {
  useSidebarStore.setState({ projects: {}, folded: {}, seen: {}, more: {}, query: {} });
  useTerminalStore.getState().closeAll();
  toastQueue.clear();
});

describe('a conversation in a shared folder that is not there now', () => {
  it('says what is wrong with the folder, in the list and when it is chosen', async () => {
    const { list, user, router, unmount } = await show(OLD_SITE);
    const row = await within(list).findByRole('row', { name: /^old-site，.*磁碟未連接/ });
    expect(row).not.toHaveAccessibleName(/只在沙箱裡/);
    expect(within(row).getByTitle(/「Archive」磁碟沒有連接$/)).toHaveAttribute(
      'title',
      `${OLD_SITE}\n「Archive」磁碟沒有連接`,
    );

    await user.click(await within(list).findByRole('row', { name: /RSS/ }));
    const said = await screen.findByRole('alertdialog', { name: '「Archive」磁碟沒有連接' });
    expect(said).toHaveTextContent('接上後，帳號會自動重新取得這個資料夾。');
    // Nothing to run in the account's Linux: the folder is not there either.
    expect(within(said).queryByRole('button', { name: '複製指令' })).toBeNull();
    expect(useTerminalStore.getState().order[1] ?? []).toEqual([]);
    await user.click(within(said).getByRole('button', { name: '前往共用資料夾' }));
    await waitFor(() => expect(router.state.location.pathname).toBe('/folders'));
    unmount();
  });

  it('says so in the folder’s menu too, where its conversations cannot be opened', async () => {
    const { list, user, unmount } = await show(OLD_SITE);
    (await within(list).findByRole('row', { name: /^old-site，/ })).focus();
    await user.keyboard('{Shift>}{F10}{/Shift}');
    const open = await screen.findByRole('menuitem', { name: /^開啟全部對話/ });
    expect(open).toHaveAttribute('aria-disabled', 'true');
    expect(open).toHaveTextContent('磁碟未連接');
    unmount();
  });

  it('is told from one in a folder that nobody shared', async () => {
    const { list, user, copied, unmount } = await show('/Users/me/Elsewhere/site');
    await within(list).findByRole('row', { name: /^site，.*只在沙箱裡/ });
    await user.click(await within(list).findByRole('row', { name: /RSS/ }));
    const said = await screen.findByRole('alertdialog', { name: '這段對話只在帳號的沙箱裡' });
    await user.click(within(said).getByRole('button', { name: '複製指令' }));
    expect(copied).toHaveBeenCalledWith(expect.stringContaining("cd '/Users/me/Elsewhere/site'"));
    unmount();
  });
});

describe('the shared folder a path is in', () => {
  const folder = (path: string, patch: Partial<FolderView> = {}): FolderView => ({
    id: `folder of ${path}`,
    path,
    instances: [ids.work],
    readOnly: [],
    state: 'missing',
    createdAt: '2026-12-01T08:00:00Z',
    ...patch,
  });

  function Told({ path }: { path: string }) {
    const isRead = useFolders().data !== undefined;
    const away = useAwayFolder(ids.work)(path);
    const words = away ? `${away.path}: ${away.state}` : 'nothing';
    return isRead ? <output data-testid="told">{words}</output> : null;
  }

  it.each<[string, 'mac' | 'windows', FolderView[], string, string]>([
    [
      'the innermost one says what is wrong',
      'mac',
      [folder('/work'), folder('/work/site', { state: 'changed' })],
      '/work/site/blog',
      '/work/site/blog: 已變更',
    ],
    [
      'one that is there says nothing',
      'mac',
      [folder('/work', { state: 'ok' })],
      '/work/a',
      'nothing',
    ],
    [
      'another account’s says nothing',
      'mac',
      [folder('/work', { instances: [ids.research] })],
      '/work/a',
      'nothing',
    ],
    ['one beside it says nothing', 'mac', [folder('/work/a')], '/work/a-b', 'nothing'],
    [
      'on Windows, a path as Linux names it is in the folder of this computer',
      'windows',
      [folder('\\\\?\\D:\\Work', { state: 'inaccessible', issue: { cause: 'noPermission' } })],
      '/mnt/cm-host/d/work/site',
      'D:\\work\\site: 無法存取',
    ],
  ])('%s', async (_, platform, folders, path, told) => {
    pretendPlatform(platform);
    const connection = answering((method, answer) => (method === 'folder.list' ? folders : answer));
    const { unmount } = renderWithProviders(<Told path={path} />, { connection });
    expect(await screen.findByTestId('told')).toHaveTextContent(told);
    unmount();
  });
});
