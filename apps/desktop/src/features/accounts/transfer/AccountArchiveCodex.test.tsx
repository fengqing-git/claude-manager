import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { DaemonClient } from '@/ipc/client';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import type { AccountArchiveSummary, CreateAccountArchive, Language } from '@/ipc/types';
import { ids, pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import * as toasts from '@/ui/Toast';
import { CreateAccountArchiveSheet } from './CreateAccountArchiveSheet';
import { ImportAccountArchiveSheet } from './ImportAccountArchiveSheet';

const PASSWORD = 'correct horse battery';
const GOES =
  '會帶走你寫的設定、指令、技能和子代理，設定裡寫的金鑰也在內。不帶登入、對話、圖片和工作樹，匯入後要重新登入 Codex。';
const TREES = 'Codex 的 3 個工作樹不會帶走';

let connection: MockConnection;
let dispose = () => {};
beforeEach(() => {
  connection = createMockConnection({ live: false, latency: 0 });
});
afterEach(() => {
  dispose();
  dispose = () => {};
  vi.restoreAllMocks();
});

const dialog = () => within(screen.getByRole('dialog'));

describe('exporting an account with Codex', () => {
  /** Research, which is stopped, with its Codex signed in. */
  function open({ language }: { language?: Language } = {}) {
    connection.scenarios.codex.play(4, 'signedIn');
    const calls = vi.spyOn(connection.client, 'call');
    const closed = vi.fn();
    const view = renderWithProviders(
      <CreateAccountArchiveSheet instanceId={ids.research} isOpen onOpenChange={closed} />,
      { connection, language },
    );
    dispose = view.unmount;
    const asked = () =>
      calls.mock.calls.flatMap(([method, params]) =>
        method === 'account.archive.create' ? [params as CreateAccountArchive] : [],
      );
    return { ...view, asked, closed };
  }

  async function save(user: ReturnType<typeof open>['user']) {
    await user.type(await screen.findByLabelText('密碼'), PASSWORD);
    await user.type(screen.getByLabelText('再輸入一次'), PASSWORD);
    await user.click(screen.getByRole('button', { name: '匯出帳號…' }));
  }

  it('says what goes along, what does not and what to do then, before anything is done', async () => {
    const { user, asked, closed } = open();
    expect(await screen.findByText(GOES)).toBeVisible();
    expect(screen.getByText('所有對話、舊專案關聯和共用資料夾的內容')).toBeVisible();
    expect(screen.queryByText(/\/resume/)).toBeNull();
    expect(asked()).toEqual([]);
    await save(user);
    await waitFor(() => expect(closed).toHaveBeenCalledWith(false));
    expect(asked()).toMatchObject([{ withoutCodexWorktrees: false }]);
  });

  it('says it of Antigravity too, which leaves its key and sign-in behind', async () => {
    connection.scenarios.agy.play(4, 'apiKey');
    open();
    expect(await screen.findByText(GOES)).toBeVisible();
    expect(
      screen.getByText(
        /^不帶登入、API 金鑰、對話、工作樹，以及在 Antigravity 裡加的 MCP 伺服器和外掛，匯入後要重新登入/,
      ),
    ).toBeVisible();
    // Whoever denied something there would think it is still denied.
    expect(
      screen.getByText(/寫在 config\.json、projects\/ 的規則也不帶，包括「拒絕」/),
    ).toBeVisible();
  });

  it('says nothing of Codex for an account without it', async () => {
    dispose = renderWithProviders(
      <CreateAccountArchiveSheet instanceId={ids.work} isOpen onOpenChange={vi.fn()} />,
      { connection },
    ).unmount;
    expect(await screen.findByRole('heading', { name: '匯出「Work」' })).toBeVisible();
    expect(screen.getByRole('dialog')).not.toHaveTextContent('Codex');
  });

  it('asks about worktrees that stay behind, and goes on with the same file and password', async () => {
    connection.scenarios.codexStays('worktrees');
    const { user, asked, closed } = open();
    await save(user);
    expect(await dialog().findByRole('alert')).toHaveTextContent(TREES);
    expect(dialog().getByText(/沙箱的 ~\/\.codex\/worktrees/)).toBeVisible();
    // It is a question: nothing went wrong, and there is no form to fill in once more.
    expect(dialog().queryByText('詳細資訊')).toBeNull();
    expect(dialog().queryByLabelText('密碼')).toBeNull();
    expect(dialog().queryByRole('button', { name: '匯出帳號…' })).toBeNull();
    await waitFor(() => expect(dialog().getByRole('button', { name: '取消' })).toHaveFocus());
    expect(closed).not.toHaveBeenCalled();

    await user.click(dialog().getByRole('button', { name: '仍然匯出' }));
    await waitFor(() => expect(closed).toHaveBeenCalledWith(false));
    const [first, second, ...more] = asked();
    expect(more).toEqual([]);
    expect(first).toMatchObject({ password: PASSWORD, withoutCodexWorktrees: false });
    expect(second).toEqual({
      ...first,
      withoutCodexWorktrees: true,
      operation: expect.not.stringMatching(first?.operation ?? ''),
    });
  });

  it('copies nothing when they are to be seen to first', async () => {
    connection.scenarios.codexStays('worktrees');
    const { user, asked, closed } = open();
    await save(user);
    await dialog().findByRole('alert');
    await user.click(dialog().getByRole('button', { name: '取消' }));
    expect(closed).toHaveBeenCalledWith(false);
    expect(asked()).toHaveLength(1);
  });

  it('says why one with its sign-in in the keyring stays, and leads to where to sign out', async () => {
    connection.scenarios.codexStays('keyring');
    const { user, asked } = open();
    await save(user);
    expect(
      await dialog().findByText('Codex 的登入存在沙箱的金鑰環裡，這個帳號暫時匯不出來'),
    ).toBeVisible();
    expect(dialog().getByText(/^這樣的登入拿不出來，會跟著副本走。/)).toBeVisible();
    expect(dialog().queryByLabelText('密碼')).toBeNull();
    expect(dialog().queryByRole('button', { name: /匯出|重試/ })).toBeNull();
    const [, close] = dialog().getAllByRole('button', { name: '關閉' });
    await waitFor(() => expect(close).toHaveFocus());
    await user.click(dialog().getByRole('button', { name: '前往 Codex 設定' }));
    expect(await screen.findByRole('tab', { name: /^Codex/, selected: true })).toBeVisible();
    expect(asked()).toHaveLength(1);
  });

  it('asks about those of each agent on its own, and forgets no answer', async () => {
    connection.scenarios.agy.play(4, 'apiKey');
    connection.scenarios.codexStays('worktrees');
    connection.scenarios.agyStays('worktrees');
    const { user, asked, closed } = open();
    await save(user);
    expect(await dialog().findByRole('alert')).toHaveTextContent(TREES);
    await user.click(dialog().getByRole('button', { name: '仍然匯出' }));
    expect(await dialog().findByText('Antigravity 的 2 個工作樹不會帶走')).toBeVisible();
    expect(dialog().getByText(/沙箱的 ~\/\.gemini\/antigravity-cli\/worktrees/)).toBeVisible();
    expect(closed).not.toHaveBeenCalled();
    await user.click(dialog().getByRole('button', { name: '仍然匯出' }));
    await waitFor(() => expect(closed).toHaveBeenCalledWith(false));
    expect(
      asked().map((one) => [one.withoutCodexWorktrees, one.withoutAntigravityWorktrees]),
    ).toEqual([
      [false, undefined],
      [true, undefined],
      [true, true],
    ]);
  });

  it('says where to sign out of an Antigravity that is signed in elsewhere', async () => {
    connection.scenarios.agy.play(4, 'apiKey');
    connection.scenarios.agyStays('keyring');
    const { user, asked } = open();
    await save(user);
    expect(
      await dialog().findByText('Antigravity 的登入存在沙箱的金鑰環裡，這個帳號暫時匯不出來'),
    ).toBeVisible();
    expect(dialog().getByText(/當初登入 Antigravity 的那個程式裡登出/)).toBeVisible();
    expect(dialog().queryByRole('button', { name: /匯出|重試|前往/ })).toBeNull();
    const [, close] = dialog().getAllByRole('button', { name: '關閉' });
    await waitFor(() => expect(close).toHaveFocus());
    expect(asked()).toHaveLength(1);
  });

  it('says first that the sign-in to an Antigravity of one’s own goes along', async () => {
    connection.scenarios.agyStays('ownSignIn');
    const { user, asked, closed } = open();
    await save(user);
    const said = await dialog().findByRole('alert');
    expect(said).toHaveTextContent('這個帳號裡有一個 Antigravity 登入，會跟著副本走');
    expect(said).toHaveTextContent(/如果不想帶走，請取消，啟動帳號，在沙箱裡當初登入 Antigravity/);
    await waitFor(() => expect(dialog().getByRole('button', { name: '取消' })).toHaveFocus());
    await user.click(dialog().getByRole('button', { name: '仍然匯出' }));
    await waitFor(() => expect(closed).toHaveBeenCalledWith(false));
    expect(asked().map((one) => one.withAntigravitySignIn)).toEqual([undefined, true]);
  });

  it('reads in the interface language, with no word of the Mac on Windows', async () => {
    pretendPlatform('windows');
    connection.scenarios.codexStays('worktrees');
    const { user } = open({ language: 'en' });
    expect(
      await screen.findByText(/^Takes along the settings, instructions, skills/),
    ).toBeVisible();
    await user.type(screen.getByLabelText('Password'), PASSWORD);
    await user.type(screen.getByLabelText('Enter it again'), PASSWORD);
    await user.click(screen.getByRole('button', { name: 'Export account…' }));
    expect(await screen.findByText('Codex worktrees that stay behind: 3')).toBeVisible();
    expect(dialog().getByRole('button', { name: 'Export anyway' })).toBeVisible();
    expect(screen.getByRole('dialog')).not.toHaveTextContent(/\bMac\b|keychain/i);
  });
});

describe('importing the copy of an account with Codex', () => {
  const SUMMARY: AccountArchiveSummary = {
    schema: 6,
    platform: 'macos',
    architecture: 'aarch64',
    createdAt: '2026-10-16T00:00:00Z',
    appVersion: '0.1.0',
    accountId: ids.work,
    name: 'Work',
    slot: 1,
    fileCount: 5,
    logicalBytes: 1024,
    storedBytes: 512,
    includesLinux: true,
    includesBrowser: false,
    conversationScope: 'excluded',
    externalFolders: [],
  };

  async function unlock(
    has: Pick<AccountArchiveSummary, 'hasClaude' | 'hasCodex' | 'hasAntigravity'>,
  ) {
    const original = connection.client.call.bind(connection.client);
    connection.client.call = ((method: string, params: unknown) => {
      if (method === 'account.archive.inspect') return Promise.resolve({ ...SUMMARY, ...has });
      if (method === 'account.archive.import') {
        return Promise.resolve({ id: ids.work, name: 'Work', slot: 5, externalFolders: [] });
      }
      return original(method as never, params as never);
    }) as DaemonClient['call'];
    const closed = vi.fn();
    const view = renderWithProviders(<ImportAccountArchiveSheet isOpen onOpenChange={closed} />, {
      connection,
    });
    dispose = view.unmount;
    await view.user.click(await screen.findByRole('button', { name: '選擇檔案…' }));
    await view.user.type(await screen.findByLabelText('密碼'), PASSWORD);
    await view.user.click(screen.getByRole('button', { name: '繼續' }));
    await screen.findByText('沙箱磁碟與帳號資料');
    return { ...view, closed };
  }

  it.each([
    ['alone', { hasClaude: false, hasCodex: true }],
    ['beside Claude', { hasClaude: true, hasCodex: true }],
  ])('says to sign in to Codex again, before and after: %s', async (_, has) => {
    const toast = vi.spyOn(toasts, 'showToast');
    const { user, closed } = await unlock(has);
    expect(dialog().getByText('匯入後要重新登入')).toBeVisible();
    expect(dialog().getByText('不包含對話歷史')).toBeVisible();
    expect(screen.getByRole('dialog')).not.toHaveTextContent(/\/resume|Claude 對話/);
    await user.click(screen.getByRole('button', { name: '匯入帳號' }));
    await waitFor(() => expect(closed).toHaveBeenCalledWith(false));
    expect(toast).toHaveBeenCalledWith(
      expect.objectContaining({ description: '啟動帳號後，要重新登入 Codex。' }),
    );
  });

  it('says so of each agent that is to be signed in again', async () => {
    const toast = vi.spyOn(toasts, 'showToast');
    const { user, closed } = await unlock({ hasCodex: true, hasAntigravity: true });
    expect(dialog().getByText('Codex')).toBeVisible();
    expect(dialog().getByText('Antigravity')).toBeVisible();
    expect(dialog().getAllByText('匯入後要重新登入')).toHaveLength(2);
    await user.click(screen.getByRole('button', { name: '匯入帳號' }));
    await waitFor(() => expect(closed).toHaveBeenCalledWith(false));
    expect(toast).toHaveBeenCalledWith(
      expect.objectContaining({ description: '啟動帳號後，要重新登入 Codex 和 Antigravity。' }),
    );
  });

  it('says nothing of it for one with Claude alone', async () => {
    await unlock({ hasClaude: true, hasCodex: false });
    expect(dialog().getByText('不包含 /resume 對話歷史')).toBeVisible();
    expect(dialog().queryByText(/重新登入/)).toBeNull();
    expect(screen.getByRole('dialog')).not.toHaveTextContent('Codex');
  });
});
