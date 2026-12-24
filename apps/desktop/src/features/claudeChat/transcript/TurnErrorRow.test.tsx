import { act, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection } from '@/ipc/mock';
import type { MockEngineCase } from '@/ipc/mock/engines';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { ChatItem, ChatState } from '../chatModel';
import { useChatStore } from '../chatStore';
import { showChat } from '../chatTestKit';
import { FindRevealContext } from '../find/findReveal';
import { ReadOnlyContext } from '../stopped/readOnly';
import { NoticeRow } from './SystemRows';

type Notice = Extract<ChatItem, { kind: 'notice' }>;

const sendMessage = vi.hoisted(() => vi.fn(async () => true));
vi.mock('../composerSend', async (original) => ({
  ...(await original<typeof import('../composerSend')>()),
  sendMessage,
}));

const TAB = 'tab';
const OVERLOADED =
  'API Error: 529 Overloaded. This is a server-side issue, usually temporary — try again in a moment.';

const failed = (detail: string, change: Partial<Notice> = {}): Notice => ({
  kind: 'notice',
  id: 'e1',
  code: 'turn_error',
  detail,
  ...change,
});
const summary: ChatItem = {
  kind: 'turn_summary',
  id: 's1',
  files: 0,
  durationMs: 900,
  tokens: null,
  costUsd: null,
};
const said = (id: string): ChatItem => ({ kind: 'user', id, text: '繼續', images: [] });

function show(item: Notice, chat: Partial<ChatState> = {}) {
  showChat(TAB, { items: [said('u1'), item, summary], ...chat });
  const onShowTerminal = vi.fn();
  renderWithProviders(<NoticeRow tabId={TAB} item={item} onShowTerminal={onShowTerminal} />);
  return { onShowTerminal };
}

const goOn = () => screen.queryByRole('button', { name: '繼續' });

beforeEach(() => {
  sendMessage.mockClear();
  sendMessage.mockResolvedValue(true);
});

afterEach(() => vi.useRealTimers());

describe('a turn that ended in an error', () => {
  it('says what happened in the app’s words, Claude Code’s own under a fold', async () => {
    show(failed(OVERLOADED));
    expect(await screen.findByRole('alert')).toHaveTextContent(
      'Claude 的伺服器現在太忙，這一輪沒有做完。',
    );
    expect(screen.queryByText(OVERLOADED)).toBeNull();
    const fold = screen.getByRole('button', { name: '詳細資訊' });
    expect(fold).toHaveAttribute('aria-expanded', 'false');
    await userEvent.click(fold);
    expect(screen.getByText(OVERLOADED)).toBeVisible();
    expect(fold).toHaveAttribute('aria-expanded', 'true');
  });

  it('opens the fold when a find goes to words inside it', async () => {
    const item = failed(OVERLOADED);
    showChat(TAB, { items: [item] });
    renderWithProviders(
      <FindRevealContext value={{ itemId: item.id, serial: 1 }}>
        <NoticeRow tabId={TAB} item={item} onShowTerminal={vi.fn()} />
      </FindRevealContext>,
    );
    expect(await screen.findByText(OVERLOADED)).toBeVisible();
  });

  it('goes on with one press, telling Claude to go on and never the message again', async () => {
    let take = (_isTaken: boolean) => {};
    sendMessage.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          take = resolve;
        }),
    );
    show(failed(OVERLOADED));
    const button = await screen.findByRole('button', { name: '繼續' });
    expect(button).toHaveAccessibleDescription('按「繼續」接著做，不會把你的話再送一次。');
    await userEvent.dblClick(button);
    expect(sendMessage).toHaveBeenCalledExactlyOnceWith(TAB, '繼續', []);
    expect(button).toBeDisabled();
    await act(async () => take(true));
    // On its way, though the conversation does not show it yet.
    expect(goOn()).toBeNull();
    expect(screen.queryByText(/不會把你的話再送一次/)).toBeNull();
  });

  it('can be pressed again when it was not taken', async () => {
    sendMessage.mockResolvedValue(false);
    show(failed(OVERLOADED));
    const button = await screen.findByRole('button', { name: '繼續' });
    await userEvent.click(button);
    await waitFor(() => expect(button).toBeEnabled());
    await userEvent.click(button);
    expect(sendMessage).toHaveBeenCalledTimes(2);
  });

  it('is offered on while a notice below says that something did not go', async () => {
    const notSent: ChatItem = {
      kind: 'notice',
      id: 'local-notice-1',
      code: 'submit_failed',
      detail: 'pressAgain',
    };
    show(failed(OVERLOADED), { items: [failed(OVERLOADED), summary, notSent] });
    expect(await screen.findByRole('button', { name: '繼續' })).toBeEnabled();
  });

  it.each<[string, Partial<ChatState>]>([
    ['Claude is at work again', { isRunning: true }],
    ['a message is on its way', { awaitingTurn: true }],
    ['the chat view has to give way to the terminal', { phase: 'unavailable' }],
    ['a menu holds the terminal', { terminalMenu: true }],
    ['messages wait', { waiting: [{ id: 'q1', text: 'then this', images: [], state: 'waiting' }] }],
    ['more was said since', { items: [failed(OVERLOADED), summary, said('u2')] }],
  ])('offers nothing to press while %s', async (_, chat) => {
    show(failed(OVERLOADED), chat);
    await screen.findByRole('alert');
    expect(goOn()).toBeNull();
  });

  it('says a used-up limit and when it is over, with nothing to press', async () => {
    vi.useFakeTimers({ now: new Date(2026, 11, 23, 9, 0), toFake: ['Date'] });
    const resetsAt = new Date(2026, 11, 23, 11, 0).getTime();
    show(
      failed("You've hit your 5-hour limit · resets 11am (Asia/Taipei)", {
        limit: { window: 'five_hour', resetsAt },
      }),
    );
    expect(await screen.findByRole('alert')).toHaveTextContent('5 小時額度用完了，上午11:00 恢復');
    expect(goOn()).toBeNull();
  });

  it('says only that a limit is used up when nothing said which or until when', async () => {
    show(failed("You've hit your Opus limit", { limit: { window: 'a_new_one', resetsAt: null } }));
    expect((await screen.findByRole('alert')).textContent).toBe('額度用完了');
  });

  it('sends one whose sign-in ended to the terminal, not on', async () => {
    const { onShowTerminal } = show(
      failed('Please run /login · API Error: 401 OAuth token has expired.'),
    );
    expect(await screen.findByRole('alert')).toHaveTextContent('要重新登入才能接著做');
    expect(goOn()).toBeNull();
    await userEvent.click(screen.getByRole('button', { name: '到終端機看' }));
    expect(onShowTerminal).toHaveBeenCalledTimes(1);
  });

  it('shows words it does not know as they came', async () => {
    show(failed('API Error: 400 due to tool use concurrency issues.'));
    expect(await screen.findByRole('alert')).toHaveTextContent(
      '這一輪因錯誤結束：API Error: 400 due to tool use concurrency issues.',
    );
    expect(goOn()).toBeNull();
  });
});

describe('a turn that ended with its sign-in', () => {
  const ENDED = 'Login expired · Please run /login';
  let tab = '';
  let dispose = () => {};

  beforeEach(() => {
    tab = useTerminalStore.getState().openTab(2, 'claude', '/work', { chat: true });
  });

  afterEach(() => {
    dispose();
    dispose = () => {};
    useChatStore.getState().remove(tab);
    useTerminalStore.getState().closeTab(tab);
  });

  function open(
    which: MockEngineCase,
    { detail = ENDED, isReadOnly = false, isOld = false, reads = true } = {},
  ) {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.engines(2, which);
    connection.scenarios.authorizationEnds('done');
    if (!reads) {
      const call = connection.client.call.bind(connection.client);
      vi.spyOn(connection.client, 'call').mockImplementation(async (method, params) =>
        method === 'engine.refresh' ? new Promise<never>(() => {}) : call(method, params as never),
      );
    }
    const item = failed(detail);
    showChat(tab, { items: isOld ? [item, summary, said('u2')] : [said('u1'), item, summary] });
    const view = renderWithProviders(
      <ReadOnlyContext.Provider value={isReadOnly}>
        <NoticeRow tabId={tab} item={item} onShowTerminal={vi.fn()} />
      </ReadOnlyContext.Provider>,
      { connection },
    );
    dispose = view.unmount;
    return view;
  }

  const signIn = () => screen.queryByRole('button', { name: '登入' });

  it('signs in right there, then goes on in the same row', async () => {
    const { user } = open('cliEnded');
    await user.click(await screen.findByRole('button', { name: '登入' }));
    expect(screen.getByText('Claude 的登入失效了，要重新登入才能接著做。')).toBeInTheDocument();
    expect(await screen.findByRole('dialog')).toHaveAccessibleName('登入 CLI');
    await user.type(await screen.findByRole('textbox', { name: '驗證碼' }), 'code{Enter}');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull(), { timeout: 4000 });
    await user.click(await screen.findByRole('button', { name: '繼續' }));
    expect(signIn()).toBeNull();
    expect(screen.getByRole('alert')).toHaveTextContent('因為 Claude 的登入失效，這一輪沒有做完。');
    expect(sendMessage).toHaveBeenCalledExactlyOnceWith(tab, '繼續', []);
  });

  it('goes on at once where somebody signed in elsewhere', async () => {
    open('cliOnly');
    expect(await screen.findByRole('button', { name: '繼續' })).toBeEnabled();
    expect(signIn()).toBeNull();
  });

  it('offers nothing to go on with before the sign-in was read after the failure', async () => {
    const { queryClient } = open('cliOnly', { reads: false });
    expect(await screen.findByRole('button', { name: '到終端機看' })).toBeVisible();
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    expect(goOn()).toBeNull();
    expect(screen.getByRole('alert')).toHaveTextContent('要重新登入才能接著做');
  });

  it.each([
    ['the conversation is only read here', { isReadOnly: true }],
    ['more was said since', { isOld: true }],
    ['it is a key that was refused', { detail: 'Invalid API key · Fix external API key' }],
  ] as const)('leaves it to the terminal while %s', async (_, options) => {
    const { queryClient } = open('cliEnded', options);
    expect(await screen.findByRole('button', { name: '到終端機看' })).toBeVisible();
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    expect(signIn()).toBeNull();
    expect(goOn()).toBeNull();
  });
});

it('says that a certificate is not trusted, with nothing to press', async () => {
  show(failed('API Error: Unable to connect to API: SSL certificate has expired'));
  expect(await screen.findByRole('alert')).toHaveTextContent(
    '這個網路用了 Claude Code 不信任的憑證，連不上 Claude，這一輪沒有做完。',
  );
  expect(goOn()).toBeNull();
  expect(screen.queryByRole('button', { name: '到終端機看' })).toBeNull();
});
