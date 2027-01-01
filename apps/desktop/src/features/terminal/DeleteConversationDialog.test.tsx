// Deleting a conversation: what the dialog says goes with it, and what is said once it is done.
import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { SaidProvider } from '@/features/claudeChat/provider';
import { dismissMove } from '@/features/continueInDesktop/moveFlow';
import { moveKey, moveOf, showMove } from '@/features/continueInDesktop/moves';
import type { DaemonClient } from '@/ipc/client';
import { apiError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import type { ApiError, ConversationDeleted, DeleteConversation } from '@/ipc/types';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { DeleteConversationDialog } from './DeleteConversationDialog';
import { useTerminalStore } from './terminalStore';

vi.mock('./terminalRegistry', () => ({ disposeTerminal: vi.fn() }));

const SESSION = '0192f7a0-0006-7000-8001-000000000005';
const work = sampleInstance('work');
const move = () => moveOf(ids.work, SESSION);

interface Shown {
  provider?: SaidProvider;
  /** What a deletion that goes through answers. */
  deleted?: ConversationDeleted;
  /** Its two sides, where they are open. */
  tab?: string;
  terminal?: string;
}

/** The dialog, for a conversation at work in a terminal of the account. */
function dialog(
  answers: readonly (ApiError | null)[],
  { provider, deleted = { removed: 1 }, tab = '', terminal = '' }: Shown = {},
) {
  const subject = { instance: ids.work, slot: 1, session: SESSION, title: '首頁載入速度' };
  showMove(subject, { kind: 'waiting', work: 'busy' });
  const connection = createMockConnection({ live: false, latency: 0 });
  const real = connection.client.call.bind(connection.client);
  const left = [...answers];
  /** Whether it still waited as each deletion was asked for. */
  const waited: boolean[] = [];
  /** Whether each deletion might end what runs it. */
  const stops: (boolean | undefined)[] = [];
  vi.spyOn(connection.client, 'call').mockImplementation(((method, params) => {
    if (method !== 'conversations.delete') return real(method, params);
    waited.push(move() !== undefined);
    stops.push((params as DeleteConversation).stop);
    const refusal = left.shift();
    return refusal ? Promise.reject(refusal) : Promise.resolve(deleted);
  }) as DaemonClient['call']);
  const onOpenChange = vi.fn();
  const { tabs } = useTerminalStore.getState();
  const rendered = renderWithProviders(
    <DeleteConversationDialog
      view={work}
      tab={tabs[tab] ?? null}
      terminal={tabs[terminal]}
      title={subject.title}
      session={SESSION}
      {...(provider ? { provider } : {})}
      subSessions={0}
      onOpenChange={onOpenChange}
    />,
    { connection },
  );
  const press = async (name: string) => {
    const shown = await screen.findByRole('alertdialog');
    await rendered.user.click(within(shown).getByRole('button', { name }));
  };
  return { ...rendered, onOpenChange, press, stops, waited };
}

afterEach(() => {
  dismissMove(moveKey(ids.work, SESSION));
  useTerminalStore.getState().closeAll();
  toastQueue.clear();
});

describe('a conversation that waits to go on in Claude Desktop', () => {
  it('waits no more once it is deleted', async () => {
    const { onOpenChange, press, unmount } = dialog([null]);
    await press('刪除');
    await waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false));
    expect(move()).toBeUndefined();
    unmount();
  });

  it('waits on when it is not, until its work is cut off for that', async () => {
    const { onOpenChange, press, waited, unmount } = dialog([
      apiError('conversation_in_use', 'the conversation is open', { place: 'linux' }),
      null,
    ]);
    await press('刪除');
    await screen.findByRole('button', { name: '結束並刪除' });
    expect(move()?.step.kind).toBe('waiting');
    await press('結束並刪除');
    await waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false));
    expect(waited).toEqual([true, false]);
    unmount();
  });
});

describe('what goes with it', () => {
  const CLAUDE = /子代理紀錄、檔案檢查點與待辦清單/;
  const RECORD = /會刪掉這段對話的紀錄和它的子代理紀錄/;

  it.each([
    [undefined, CLAUDE, RECORD],
    ['claude', CLAUDE, RECORD],
    ['codex', RECORD, CLAUDE],
  ] as const)('says what the agent keeps of one (%s)', async (provider, said, unsaid) => {
    const { unmount } = dialog([], provider ? { provider } : {});
    const shown = await screen.findByRole('alertdialog');
    expect(within(shown).getByText(said)).toBeVisible();
    expect(within(shown).queryByText(unsaid)).toBeNull();
    unmount();
  });
});

describe('one that goes on in a terminal beside its chat', () => {
  it('is said to run, ended first and closed on both sides', async () => {
    const { openTab, updateTab } = useTerminalStore.getState();
    const folder = '/Users/me/Developer/app';
    const tab = openTab(1, 'claude', folder, { chat: true, provider: 'codex', resume: SESSION });
    const terminal = openTab(1, 'shell', folder, {
      continues: { provider: 'codex', session: SESSION, folder },
    });
    updateTab(tab, { phase: 'exited' });
    updateTab(terminal, { phase: 'ready' });
    const { press, stops, unmount } = dialog([null], { provider: 'codex', tab, terminal });
    expect(await screen.findByText(/會先結束再刪除/)).toBeVisible();
    await press('結束並刪除');
    await waitFor(() => expect(useTerminalStore.getState().order[1]).toEqual([]));
    expect(stops).toEqual([true]);
    unmount();
  });

  it('is not said to be ended where the terminal has it to itself, but where to end it', async () => {
    const { openTab, updateTab } = useTerminalStore.getState();
    const folder = '/Users/me/Developer/app';
    const provider = 'antigravity';
    const tab = openTab(1, 'claude', folder, { chat: true, provider, resume: SESSION });
    const terminal = openTab(1, 'shell', folder, {
      continues: { provider, session: SESSION, folder },
    });
    updateTab(terminal, { phase: 'ready' });
    const there = { place: 'terminal', provider };
    const refused = apiError('conversation_in_use', 'it goes on in a terminal', there);
    const { press, stops, unmount } = dialog([refused, null], { provider, tab, terminal });
    await press('刪除');
    expect(await screen.findByText('這段對話正在終端機裡繼續')).toBeVisible();
    expect(screen.getByText(/請先回到對話，或在那個終端機裡結束它/)).toBeVisible();
    expect(screen.queryByText(/會先結束再刪除|請等它跑完/)).toBeNull();
    expect(screen.queryByRole('button', { name: '結束並刪除' })).toBeNull();
    updateTab(terminal, { phase: 'exited' });
    await press('刪除');
    expect(await screen.findByText('已刪除「首頁載入速度」')).toBeVisible();
    expect(stops).toEqual([false, false]);
    unmount();
  });

  it('is said the same way of a terminal that only its Linux knows of', async () => {
    const refused = apiError('conversation_in_use', 'agy has it open', { place: 'terminal' });
    const { press, unmount } = dialog([refused], { provider: 'antigravity' });
    await press('刪除');
    expect(await screen.findByText('這段對話正在終端機裡繼續')).toBeVisible();
    expect(screen.getByText(/請先回到對話，或在那個終端機裡結束它/)).toBeVisible();
    expect(screen.queryByText(/請等它跑完/)).toBeNull();
    unmount();
  });
});

describe('what is said once it is done', () => {
  it('says it is gone', async () => {
    const { press, unmount } = dialog([null], { provider: 'codex' });
    await press('刪除');
    expect(await screen.findByText('已刪除「首頁載入速度」')).toBeVisible();
    unmount();
  });

  it('says that it only left the list while others forked from it need it', async () => {
    const { press, unmount } = dialog([null], {
      provider: 'codex',
      deleted: { removed: 1, isKeptForForks: true },
    });
    await press('刪除');
    expect(await screen.findByText('「首頁載入速度」還沒有真的刪掉')).toBeVisible();
    expect(
      screen.getByText('它還有分出去的對話在用，先從列表拿掉，等那些也刪了再一起刪。'),
    ).toBeVisible();
    expect(screen.queryByText('已刪除「首頁載入速度」')).toBeNull();
    unmount();
  });

  it('waits for one that a terminal’s command works in, and offers no way to end it', async () => {
    const running = apiError('conversation_in_use', 'a terminal runs it', { place: 'terminal' });
    const { onOpenChange, press, stops, unmount } = dialog([running, null], { provider: 'codex' });
    await press('刪除');
    expect(await screen.findByRole('alert')).toHaveTextContent(
      '這段對話正在終端機裡執行。請等它跑完，再刪除。',
    );
    expect(screen.queryByRole('button', { name: '結束並刪除' })).toBeNull();
    expect(onOpenChange).not.toHaveBeenCalled();
    // Once it is done there, the same button goes through.
    await press('刪除');
    expect(await screen.findByText('已刪除「首頁載入速度」')).toBeVisible();
    expect(stops).toEqual([false, false]);
    unmount();
  });

  it('leaves one that another program there has open to that program', async () => {
    const elsewhere = apiError('conversation_in_use', 'agy has it open', { place: 'elsewhere' });
    const { press, stops, unmount } = dialog([elsewhere, null], { provider: 'antigravity' });
    await press('刪除');
    expect(await screen.findByRole('alert')).toHaveTextContent(
      '這個帳號的沙箱裡，還有別的程式開著這段對話，例如編輯器。請先在那裡關掉它，再刪除。',
    );
    expect(screen.queryByRole('button', { name: '結束並刪除' })).toBeNull();
    await press('刪除');
    expect(await screen.findByText('已刪除「首頁載入速度」')).toBeVisible();
    expect(stops).toEqual([false, false]);
    unmount();
  });

  it('asks before it ends one at work, whoever it is with', async () => {
    const { press, unmount } = dialog(
      [apiError('conversation_in_use', 'a turn runs', { place: 'linux' }), null],
      { provider: 'codex' },
    );
    await press('刪除');
    expect(await screen.findByRole('alert')).toHaveTextContent('要結束它並刪除嗎？');
    await press('結束並刪除');
    expect(await screen.findByText('已刪除「首頁載入速度」')).toBeVisible();
    unmount();
  });
});
