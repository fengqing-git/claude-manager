import { screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { renderWithProviders } from '@/test/renderWithProviders';
import { peekHandover, takeHandover } from '../branch/handover';
import type { ChatItem } from '../chatModel';
import { useChatStore } from '../chatStore';
import { showChat } from '../chatTestKit';
import { AccountSwitchNotice } from './AccountSwitchNotice';
import type { AccountDialog } from './accountDialog';

const terminal = () => useTerminalStore.getState();

const ACME_DIALOG: AccountDialog = {
  reason: 'unknown',
  startedAs: 'lab@example.org (Acme)',
  signedInAs: 'me@example.com (Acme)',
  organization: null,
};

const ITEMS: ChatItem[] = [
  { kind: 'user', id: 'u1', text: 'Fix the login page', images: [] },
  { kind: 'assistant', id: 'a1', text: 'The form posts to the old address.' },
  { kind: 'user', id: 'u2', text: 'Use the new one, then run the tests', images: [] },
  { kind: 'assistant', id: 'a2', text: 'Done: 42 tests pass.' },
];

function openChat(dialog: AccountDialog | null, items: ChatItem[] = ITEMS): string {
  const id = terminal().openTab(1, 'claude', '/work', { chat: true });
  showChat(id, { accountDialog: dialog, items });
  return id;
}

const REGION = '這段對話屬於另一個帳號';

function show(tabId: string) {
  return renderWithProviders(
    <>
      <p>chat</p>
      <AccountSwitchNotice tabId={tabId} />
    </>,
    { route: '/chat', path: '/chat' },
  );
}

afterEach(() => {
  for (const id of Object.keys(terminal().tabs)) {
    takeHandover(id);
    terminal().closeTab(id);
    useChatStore.getState().remove(id);
  }
});

describe('the notice of a conversation another account started', () => {
  it('says nothing while Claude Code asks nothing', async () => {
    const { unmount } = show(openChat(null));
    expect(await screen.findByText('chat')).toBeVisible();
    expect(screen.queryByRole('region', { name: REGION })).not.toBeInTheDocument();
    unmount();
  });

  it('tells why Claude Code asks, and offers no way to agree while that is off', async () => {
    const { unmount } = show(openChat(ACME_DIALOG));
    const notice = await screen.findByRole('region', { name: REGION });
    expect(notice).toHaveTextContent(
      '這段對話是 lab@example.org (Acme) 開的，現在登入的是 me@example.com (Acme)。Claude Code 在終端機裡問接下來怎麼辦。',
    );
    expect(notice).toHaveTextContent('「Copy to …」會把整段對話（包括 Claude 讀過的檔案）');
    expect(screen.getByRole('button', { name: '到終端機看' })).toBeVisible();
    expect(screen.getByRole('button', { name: '新開對話並附摘要' })).toBeVisible();
    expect(screen.queryByRole('button', { name: /設定/ })).not.toBeInTheDocument();
    unmount();
  });

  it.each([
    [
      'otherOrganization',
      '這段對話是 lab@example.org (Acme) 開的，現在登入的是 me@example.com (Acme)。兩個帳號不在同一個組織，App 不會替你選。',
    ],
    ['stopped', 'App 替你選的時候畫面和預期不一樣，已經停下，請在終端機裡自己選。'],
    ['unknown', 'Claude Code 在終端機裡問接下來怎麼辦。'],
    [
      'notAgreed',
      '這段對話是 lab@example.org (Acme) 開的，現在登入的是 me@example.com (Acme)。兩個帳號在同一個組織，你還沒同意讓 App 替你複製。',
    ],
  ] as const)('says %s in its own words, with no way to agree', async (reason, text) => {
    const { unmount } = show(openChat({ ...ACME_DIALOG, reason }));
    expect(await screen.findByRole('region', { name: REGION })).toHaveTextContent(text);
    expect(screen.queryByRole('button', { name: /設定/ })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: '新開對話並附摘要' })).toBeVisible();
    unmount();
  });

  it('names nobody it was not told of', async () => {
    const dialog = { ...ACME_DIALOG, reason: 'otherOrganization' as const };
    const { unmount } = show(openChat({ ...dialog, startedAs: null, signedInAs: null }));
    expect(await screen.findByRole('region', { name: REGION })).toHaveTextContent(
      '這段對話是另一個帳號開的，現在登入的是這個帳號。',
    );
    unmount();
  });

  it('says only that Claude Code asks when the screen named nobody', async () => {
    const { unmount } = show(openChat({ ...ACME_DIALOG, startedAs: null, signedInAs: null }));
    expect(await screen.findByRole('region', { name: REGION })).toHaveTextContent(
      'Claude Code 在終端機裡問這段對話該歸哪個帳號。',
    );
    unmount();
  });

  it('opens a new conversation in the same account and folder, a summary waiting in its box', async () => {
    const tabId = openChat(ACME_DIALOG);
    const before = Object.keys(terminal().tabs);
    const { user, unmount } = show(tabId);

    await user.click(await screen.findByRole('button', { name: '新開對話並附摘要' }));
    const opened = Object.keys(terminal().tabs).find((id) => !before.includes(id));
    expect(opened).toBeDefined();
    const tab = terminal().tabs[opened ?? ''];
    expect(tab).toMatchObject({ slot: 1, cwd: '/work', chat: true });
    expect(tab?.resume).toBeUndefined();
    expect(terminal().active[1]).toBe(opened);
    const handover = peekHandover(opened ?? '');
    expect(handover?.send).toBeUndefined();
    expect(handover?.text).toContain('以下是那段對話的摘要');
    expect(handover?.text).toContain('最初的請求：\nFix the login page');
    expect(handover?.text).toContain('我：Use the new one, then run the tests');
    expect(handover?.text).toContain('Claude：Done: 42 tests pass.');
    unmount();
  });
});
