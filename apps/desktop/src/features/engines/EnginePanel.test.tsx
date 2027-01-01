import { act, screen, waitFor, within } from '@testing-library/react';
import { type ReactNode, useState } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  EDIT_PROXY,
  NOT_READ,
  notStored,
  toWhatIsMissing,
} from '@/features/errors/proxyFixTestKit';
import { apiError, DaemonError } from '@/ipc/errors';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import type { MockEngineCase } from '@/ipc/mock/engines';
import { ids } from '@/ipc/mock/fixtures';
import { useInstanceById } from '@/ipc/queries';
import type { ApiError, ClaudeEngine } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { useEngineSignIn } from './authorizations';
import { EnginePanel } from './EnginePanel';
import { useEngineOffers } from './offers/useEngineOffers';

const NOT_AUTHORIZED = apiError('engine_not_authorized', 'no', {
  engine: 'desktop',
  email: 'studio@example.com',
});
const signedOut = (engine: ClaudeEngine) => apiError('engine_signed_out', 'no', { engine });
/** Going on with Claude Desktop's account, where the CLI is signed out. */
const DESKTOPS = '用桌面版的帳號，按一次同意';
const DECLINED = /^這個帳號設了 API 金鑰（ANTHROPIC_API_KEY），但你沒有同意 .*\/config/;

interface Seen {
  onReady: () => void;
  onUse: (engine: ClaudeEngine) => void;
}

function Panel({ error, choice, ...seen }: Seen & { error: ApiError; choice?: ClaudeEngine }) {
  const view = useInstanceById(ids.personal);
  return view ? <EnginePanel view={view} choice={choice} error={error} {...seen} /> : null;
}

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
  toastQueue.clear();
});

function open(
  which: MockEngineCase,
  error: ApiError,
  choice?: ClaudeEngine,
  prepare?: (connection: MockConnection) => void,
  beside?: ReactNode,
) {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.engines(2, which);
  prepare?.(connection);
  const call = vi.spyOn(connection.client, 'call');
  const seen = { onReady: vi.fn(), onUse: vi.fn() };
  const view = renderWithProviders(
    <>
      <Panel error={error} choice={choice} {...seen} />
      {beside}
    </>,
    { connection },
  );
  dispose = view.unmount;
  return { ...view, ...seen, call };
}

const agree = async (user: ReturnType<typeof open>['user']) =>
  user.type(await screen.findByRole('textbox', { name: '驗證碼' }), 'code{Enter}');

/** The tab asks something before it starts, in a dialog, and the person puts that aside. */
async function putAsideTabsQuestion() {
  const dialog = document.createElement('div');
  dialog.dataset.modalOverlay = '';
  await act(async () => document.body.append(dialog));
  await act(async () => dialog.remove());
}

/** The two ways to a sign-in, the one to take first. */
async function ways(): Promise<[first: HTMLElement, second: HTMLElement]> {
  const group = within(await screen.findByRole('group', { name: '登入方式' }));
  const [first, second, ...others] = group.getAllByRole('button');
  if (!first || !second || others.length > 0) throw new Error('not two ways');
  return [first, second];
}

describe('a conversation that waits for an authorization', () => {
  it('says whose it is, is authorized without a terminal, and starts by itself', async () => {
    const { user, onReady, onUse, call } = open('desktopOnly', NOT_AUTHORIZED);
    expect(await screen.findByRole('heading', { name: '授權後就能開始' })).toBeVisible();
    expect(screen.getByText('studio@example.com')).toBeVisible();
    await user.click(screen.getByRole('button', { name: DESKTOPS }));
    expect(await screen.findByRole('heading', { name: '授權桌面版的帳號' })).toBeVisible();
    expect(onReady).not.toHaveBeenCalled();
    await agree(user);
    expect(await screen.findByText('授權好了')).toBeVisible();
    await waitFor(() => expect(onReady).toHaveBeenCalledTimes(1), { timeout: 3000 });
    expect(onUse).not.toHaveBeenCalled();
    expect(call.mock.calls.filter(([method]) => method === 'engine.authorize')).toHaveLength(1);
  });

  it('puts Claude Desktop’s account first, and the CLI’s own sign-in under it', async () => {
    open('desktopOnly', NOT_AUTHORIZED);
    const [first, second] = await ways();
    expect(first).toHaveAccessibleName(DESKTOPS);
    expect(first).toHaveAccessibleDescription('studio@example.com');
    expect(first).toHaveFocus();
    expect(second).toHaveAccessibleName('CLI 登入');
  });

  it('puts it first where the CLI was asked for too, and goes on with it', async () => {
    const { user, onReady, onUse, call } = open('desktopOnly', signedOut('cli'), 'cli');
    const [first] = await ways();
    expect(first).toHaveAccessibleName(DESKTOPS);
    await user.click(first);
    expect(call).toHaveBeenCalledWith('engine.authorize', {
      instance: ids.personal,
      engine: 'desktop',
    });
    await agree(user);
    await waitFor(() => expect(onUse).toHaveBeenCalledWith('desktop'), { timeout: 3000 });
    await putAsideTabsQuestion();
    await user.click(await screen.findByRole('button', { name: '繼續' }));
    expect(onUse.mock.calls).toEqual([['desktop'], ['desktop']]);
    expect(onReady).not.toHaveBeenCalled();
  });

  it('starts by itself when it was authorized elsewhere', async () => {
    const { connection, onReady } = open('desktopOnly', NOT_AUTHORIZED);
    await screen.findByRole('heading', { name: '授權後就能開始' });
    act(() => connection.scenarios.engines(2, 'desktopReady'));
    await waitFor(() => expect(onReady).toHaveBeenCalledTimes(1), { timeout: 3000 });
  });

  it('is the person’s to go on once the tab asked them first', { timeout: 15_000 }, async () => {
    const { user, connection, onReady } = open('desktopOnly', NOT_AUTHORIZED);
    await screen.findByRole('heading', { name: '授權後就能開始' });
    act(() => connection.scenarios.engines(2, 'desktopReady'));
    await waitFor(() => expect(onReady).toHaveBeenCalledTimes(1), { timeout: 3000 });
    // On its way, which is nothing to press.
    expect(screen.queryByRole('button', { name: '繼續' })).toBeNull();
    // The conversation is open in Claude Desktop too, and they leave it at that.
    await putAsideTabsQuestion();
    const goOn = await screen.findByRole('button', { name: '繼續' });
    expect(screen.getByRole('status')).toHaveTextContent('studio@example.com');
    await new Promise((resolve) => setTimeout(resolve, 1200));
    expect(onReady).toHaveBeenCalledTimes(1);
    await user.click(goOn);
    await user.click(goOn);
    expect(onReady).toHaveBeenCalledTimes(2);
    await putAsideTabsQuestion();
    await waitFor(() => expect(goOn).not.toHaveAttribute('data-pending'));
    await user.click(goOn);
    expect(onReady).toHaveBeenCalledTimes(3);
  });

  it('starts by itself after another sign-in here, where it was refused again', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.engines(2, 'desktopOnly');
    const onReady = vi.fn();
    let refuseAgain = () => {};
    function Tab() {
      const [error, setError] = useState(NOT_AUTHORIZED);
      refuseAgain = () => setError({ ...NOT_AUTHORIZED });
      return <Panel error={error} choice="desktop" onReady={onReady} onUse={vi.fn()} />;
    }
    const { user, unmount } = renderWithProviders(<Tab />, { connection });
    dispose = unmount;
    await screen.findByRole('heading', { name: '授權後就能開始' });
    act(() => connection.scenarios.engines(2, 'desktopReady'));
    await waitFor(() => expect(onReady).toHaveBeenCalledTimes(1), { timeout: 3000 });
    act(() => {
      connection.scenarios.engines(2, 'desktopOnly');
      refuseAgain();
    });
    await user.click(await screen.findByRole('button', { name: DESKTOPS }));
    await agree(user);
    await waitFor(() => expect(onReady).toHaveBeenCalledTimes(2), { timeout: 3000 });
  });

  it('does not start over and over when the account looked ready before', async () => {
    const { user, onReady } = open('desktopReady', NOT_AUTHORIZED);
    expect(await screen.findByRole('button', { name: '授權' })).toBeVisible();
    await new Promise((resolve) => setTimeout(resolve, 1200));
    expect(onReady).not.toHaveBeenCalled();
    // The person may: it was authorized while the tab was off the screen, say.
    await user.click(screen.getByRole('button', { name: '再試一次' }));
    expect(onReady).toHaveBeenCalledOnce();
  });

  it('says that Claude Desktop changed its account', async () => {
    open('changed', NOT_AUTHORIZED);
    expect(
      await screen.findByRole('heading', { name: '桌面版換了帳號，要再授權一次' }),
    ).toBeVisible();
  });

  it('goes on with the CLI instead, where that is signed in', async () => {
    const { user, onUse } = open('bothUnauthorized', NOT_AUTHORIZED, 'desktop');
    await user.click(await screen.findByRole('button', { name: /^改用 CLI（.+）繼續$/ }));
    expect(onUse).toHaveBeenCalledWith('cli');
  });

  it('says that a key keeps it from working, and offers no sign-in', async () => {
    const error = apiError('engine_not_authorized', 'no', { engine: 'desktop', reason: 'key' });
    const { user, onReady } = open('both', error, 'desktop');
    expect(
      await screen.findByRole('heading', { name: '這個 Linux 設了金鑰，桌面版引擎不能用' }),
    ).toBeVisible();
    expect(screen.queryByRole('button', { name: '授權' })).toBeNull();
    expect(screen.getByRole('button', { name: /^改用 CLI（.+）繼續$/ })).toBeVisible();
    await user.click(screen.getByRole('button', { name: '再試一次' }));
    expect(onReady).toHaveBeenCalledTimes(1);
  });

  it('falls back to the CLI’s own sign-in, and goes on with it', async () => {
    const { user, onUse, onReady } = open('desktopOnly', NOT_AUTHORIZED);
    await user.click(await screen.findByRole('button', { name: 'CLI 登入' }));
    expect(await screen.findByRole('heading', { name: '登入 CLI' })).toBeVisible();
    await agree(user);
    // 自動 comes to the CLI once it is signed in: the conversation starts as it is.
    await waitFor(() => expect(onReady).toHaveBeenCalledTimes(1), { timeout: 3000 });
    expect(onUse).not.toHaveBeenCalled();
  });

  it('names another account that agreed, and goes back when that is put aside', async () => {
    const { user, onReady } = open('desktopOnly', NOT_AUTHORIZED, undefined, ({ scenarios }) =>
      scenarios.authorizationEnds('wrongAccount'),
    );
    await user.click(await screen.findByRole('button', { name: DESKTOPS }));
    await agree(user);
    expect(await screen.findByText(/剛才同意的是 someone@example\.org/)).toBeVisible();
    expect(screen.getByRole('button', { name: '再授權一次' })).toBeVisible();
    expect(screen.getByRole('button', { name: '在桌面版換帳號' })).toBeVisible();
    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(await screen.findByRole('heading', { name: '授權後就能開始' })).toBeVisible();
    expect(onReady).not.toHaveBeenCalled();
  });

  it('says it ran out of time', async () => {
    const { user } = open('desktopOnly', NOT_AUTHORIZED, undefined, ({ scenarios }) =>
      scenarios.authorizationEnds('expired'),
    );
    await user.click(await screen.findByRole('button', { name: DESKTOPS }));
    expect(await screen.findByText('授權逾時了')).toBeVisible();
  });

  it.each([
    ['could not be read', NOT_READ, ['再授權一次 primary']],
    [
      'has nothing stored for it',
      notStored('Taipei'),
      ['再授權一次 secondary', `${EDIT_PROXY} primary`],
    ],
  ])('puts first what helps where the account’s proxy %s', async (_, error, offered) => {
    const { user } = open('desktopOnly', NOT_AUTHORIZED, undefined, ({ client }) => {
      const answer = client.call.bind(client);
      client.call = ((method, params) =>
        method === 'engine.authorize'
          ? Promise.reject(new DaemonError(error))
          : answer(method, params)) as typeof client.call;
    });
    await user.click(await screen.findByRole('button', { name: DESKTOPS }));
    const again = await screen.findByRole('button', { name: '再授權一次' });
    const beside = within(again.parentElement as HTMLElement).getAllByRole('button');
    expect(beside.map(({ textContent, dataset }) => `${textContent} ${dataset.variant}`)).toEqual([
      '取消 plain',
      ...offered,
    ]);
    for (const edit of screen.queryAllByRole('button', { name: EDIT_PROXY })) {
      await toWhatIsMissing(user, edit);
    }
  });
});

/** What the main window asks beside the conversation. */
function Questions() {
  useEngineOffers();
  return null;
}

describe('a conversation somebody signs in from', () => {
  it('keeps questions about other accounts away meanwhile', { timeout: 15_000 }, async () => {
    const asksAboutWork = (connection: MockConnection) =>
      connection.scenarios.engines(1, 'offerDesktopOnly');
    const about = /Work 的對話也能用這個帳號/;
    const { connection, user } = open(
      'desktopOnly',
      NOT_AUTHORIZED,
      undefined,
      asksAboutWork,
      <Questions />,
    );
    connection.scenarios.authorizationEnds('failed');
    expect(await screen.findByText(about, undefined, { timeout: 4000 })).toBeVisible();
    await user.click(screen.getByRole('button', { name: DESKTOPS }));
    await waitFor(() => expect(screen.queryByText(about)).toBeNull());
    await agree(user);
    // Nor while it says what went wrong.
    await screen.findByText('沒能完成授權');
    await new Promise((resolve) => setTimeout(resolve, 800));
    expect(screen.queryByText(about)).toBeNull();
    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(await screen.findByText(about, undefined, { timeout: 4000 })).toBeVisible();
  });
});

describe('a conversation whose CLI sign-in ended, with another account in Claude Desktop', () => {
  const ENDED = apiError('engine_sign_in_ended', 'no', { engine: 'cli' });
  const OTHER = { name: '改用桌面版（studio@example.com）繼續' };

  it('offers that account itself, so that nothing else asks', async () => {
    open('offerCliEnded', ENDED, undefined, undefined, <Questions />);
    expect(await screen.findByRole('heading', { name: 'CLI 的登入已結束' })).toBeVisible();
    expect(screen.getByRole('button', OTHER)).toBeVisible();
    await new Promise((resolve) => setTimeout(resolve, 800));
    expect(toastQueue.visibleToasts).toHaveLength(0);
  });

  it('never moves to that account by itself once it is authorized elsewhere', async () => {
    const { user, connection, onReady, onUse } = open('offerCliEnded', ENDED);
    await screen.findByRole('heading', { name: 'CLI 的登入已結束' });
    await act(async () => {
      await connection.client.call('engine.authorize', {
        instance: ids.personal,
        engine: 'desktop',
      });
    });
    await agree(user);
    const other = await screen.findByRole('button', OTHER);
    await new Promise((resolve) => setTimeout(resolve, 1200));
    expect(onUse).not.toHaveBeenCalled();
    expect(onReady).not.toHaveBeenCalled();
    await user.click(other);
    expect(onUse.mock.calls).toEqual([['desktop']]);
  });
});

describe('a conversation nobody is signed in for', () => {
  it('offers both ways, and starts once the CLI is signed in to', async () => {
    const { user, onReady, call } = open('nobody', signedOut('cli'));
    expect(await screen.findByRole('heading', { name: '這個帳號還沒登入 Claude' })).toBeVisible();
    expect(screen.getByRole('button', { name: '桌面版登入' })).toBeVisible();
    await user.click(screen.getByRole('button', { name: 'CLI 登入' }));
    expect(call).toHaveBeenCalledWith('engine.authorize', {
      instance: ids.personal,
      engine: 'cli',
    });
    await agree(user);
    await waitFor(() => expect(onReady).toHaveBeenCalledTimes(1), { timeout: 3000 });
  });

  it('goes on to the authorization once Claude Desktop is signed in to', async () => {
    const { connection } = open('nobody', signedOut('cli'));
    await screen.findByRole('heading', { name: '這個帳號還沒登入 Claude' });
    act(() => connection.scenarios.engines(2, 'desktopOnly'));
    expect(await screen.findByRole('button', { name: DESKTOPS })).toBeVisible();
    expect(screen.getByText('studio@example.com')).toBeVisible();
  });

  it('starts as it is once 自動 comes to an engine that works', async () => {
    const { connection, onReady, onUse } = open('nobody', signedOut('cli'));
    await screen.findByRole('heading', { name: '這個帳號還沒登入 Claude' });
    act(() => connection.scenarios.engines(2, 'desktopReady'));
    await waitFor(() => expect(onReady).toHaveBeenCalledTimes(1), { timeout: 3000 });
    expect(onUse).not.toHaveBeenCalled();
  });

  it('says only the chosen one is signed out, and offers the other', async () => {
    const { user, onUse } = open('cliOnly', signedOut('desktop'), 'desktop');
    expect(await screen.findByRole('heading', { name: '桌面版還沒登入' })).toBeVisible();
    expect(screen.getByRole('button', { name: '開桌面版登入' })).toBeVisible();
    await user.click(screen.getByRole('button', { name: /^改用 CLI（.+）繼續$/ }));
    expect(onUse).toHaveBeenCalledWith('cli');
  });

  it('says why Claude Desktop’s API is no sign-in for it', async () => {
    const { connection } = open('desktopApi', signedOut('cli'));
    expect(await screen.findByRole('heading', { name: '這個帳號還沒有能用的登入' })).toBeVisible();
    const why = '對話用不了桌面版的 API 登入，要另外登入 Claude 帳號。';
    expect(screen.getByText(why)).toBeVisible();
    expect(screen.getByRole('button', { name: 'CLI 登入' })).toBeVisible();
    act(() => connection.scenarios.engines(2, 'nobody'));
    expect(await screen.findByRole('heading', { name: '這個帳號還沒登入 Claude' })).toBeVisible();
    expect(screen.queryByText(why)).toBeNull();
  });

  it('says why a key that only terminals read is no sign-in for it, and starts once it is', async () => {
    const { connection, onReady } = open('cliTerminal', signedOut('cli'));
    expect(await screen.findByRole('heading', { name: '這個帳號還沒有能用的登入' })).toBeVisible();
    expect(
      screen.getByText(/^只在終端機裡用 API 登入。.*寫進 ~\/\.claude\/settings\.json 的 env/),
    ).toBeVisible();
    expect(screen.getByRole('button', { name: 'CLI 登入' })).toBeVisible();
    act(() => connection.scenarios.engines(2, 'cliApi'));
    await waitFor(() => expect(onReady).toHaveBeenCalledTimes(1), { timeout: 3000 });
  });

  it('says that they declined its key, and starts once they agreed to it', async () => {
    const { connection, onReady } = open('cliKeyDeclined', signedOut('cli'));
    expect(await screen.findByRole('heading', { name: '這個帳號還沒有能用的登入' })).toBeVisible();
    expect(screen.getByText(DECLINED)).toBeVisible();
    expect(screen.getByRole('button', { name: '桌面版登入' })).toBeVisible();
    expect(screen.getByRole('button', { name: 'CLI 登入' })).toBeVisible();
    act(() => connection.scenarios.engines(2, 'cliApi'));
    await waitFor(() => expect(onReady).toHaveBeenCalledTimes(1), { timeout: 3000 });
  });

  it('starts by itself where an API works in place of a sign-in that ended', async () => {
    const { connection, onReady } = open('cliEnded', signedOut('cli'), 'cli');
    await screen.findByRole('heading', { name: 'CLI 的登入已結束' });
    act(() => connection.scenarios.engines(2, 'cliApiBefore'));
    await waitFor(() => expect(onReady).toHaveBeenCalledTimes(1), { timeout: 3000 });
  });

  it('opens Claude Desktop where somebody may be signed in to it already', async () => {
    open('desktopUnsure', signedOut('desktop'), 'desktop');
    expect(await screen.findByRole('heading', { name: '桌面版還沒有能用的登入' })).toBeVisible();
    expect(screen.getByText(/^在桌面版的 Code 分頁開始一段對話後/)).toBeVisible();
    expect(screen.getByRole('button', { name: '開啟桌面版' })).toBeVisible();
    expect(screen.getByRole('button', { name: /^改用 CLI（.+）繼續$/ })).toBeVisible();
  });

  it('leads on with Claude Desktop’s account where that works already', async () => {
    const { user, onUse } = open('desktopReady', signedOut('cli'), 'cli');
    const goOn = await screen.findByRole('button', { name: /^改用桌面版（.+）繼續$/ });
    const signIn = screen.getByRole('button', { name: '登入 CLI' });
    expect(goOn).toHaveAttribute('data-variant', 'primary');
    expect(signIn).toHaveAttribute('data-variant', 'secondary');
    expect(signIn).toHaveFocus();
    expect(signIn.compareDocumentPosition(goOn)).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
    await user.click(goOn);
    expect(onUse).toHaveBeenCalledWith('desktop');
  });

  it('starts only once with the other one they chose', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.engines(2, 'cliOnly');
    const onReady = vi.fn();
    const onUse = vi.fn();
    const refused = signedOut('desktop');
    function Tab() {
      const [choice, setChoice] = useState<ClaudeEngine>('desktop');
      return (
        <Panel
          error={refused}
          choice={choice}
          onReady={onReady}
          onUse={(engine) => {
            onUse(engine);
            setChoice(engine);
          }}
        />
      );
    }
    const { user, unmount } = renderWithProviders(<Tab />, { connection });
    dispose = unmount;
    await user.click(await screen.findByRole('button', { name: /^改用 CLI（.+）繼續$/ }));
    await new Promise((resolve) => setTimeout(resolve, 1200));
    expect(onUse.mock.calls).toEqual([['cli']]);
    expect(onReady).not.toHaveBeenCalled();
    await putAsideTabsQuestion();
    await user.click(await screen.findByRole('button', { name: '繼續' }));
    expect(onReady).toHaveBeenCalledTimes(1);
  });

  it.each<[MockEngineCase, boolean]>([
    ['cliEnded', false],
    ['cliEndedKeyDeclined', true],
  ])(
    'signs in again where the CLI’s sign-in ended (%s; says that its key was declined: %s)',
    async (which, isDeclined) => {
      const { user } = open(which, apiError('engine_sign_in_ended', 'no', { engine: 'cli' }));
      expect(await screen.findByRole('heading', { name: 'CLI 的登入已結束' })).toBeVisible();
      expect(screen.getByText('hello@example.net')).toBeVisible();
      expect(screen.queryAllByText(DECLINED)).toHaveLength(isDeclined ? 1 : 0);
      await user.click(screen.getByRole('button', { name: '登入 CLI' }));
      expect(await screen.findByRole('textbox', { name: '驗證碼' })).toBeVisible();
    },
  );
});

describe('a conversation right after somebody signed in to Claude Desktop', () => {
  it.each([
    // Nobody was signed in to either before.
    ['offerUnnamed', signedOut('cli')],
    // Somebody was, and nobody knows whether this is the same person.
    ['offerReturned', NOT_AUTHORIZED],
  ] as const)('goes on as whoever that was, naming nobody (%s)', async (which, error) => {
    const { user, onReady, call } = open(which, error);
    const [first, second] = await ways();
    expect(first).toHaveAccessibleName('用剛才登入的帳號');
    expect(first).toHaveAccessibleDescription('你剛登入了 Claude 桌面版，在授權頁確認帳號並同意');
    expect(first).toHaveFocus();
    expect(second).toHaveAccessibleName('CLI 登入');
    expect(screen.queryByText(/studio@example\.com/)).toBeNull();

    await user.click(first);
    expect(call).toHaveBeenCalledWith('engine.authorize', {
      instance: ids.personal,
      engine: 'cli',
    });
    expect(await screen.findByRole('heading', { name: '授權 Personal 的對話' })).toBeVisible();
    expect(screen.getByText('在授權頁確認是哪個帳號，再同意。')).toBeVisible();
    await agree(user);
    expect(await screen.findByText('授權好了')).toBeVisible();
    await waitFor(() => expect(onReady).toHaveBeenCalledTimes(1), { timeout: 3000 });
  });

  it.each([
    [true, '授權 Personal 的對話', '沒能完成授權', '再授權一次'],
    [false, '登入 CLI', '沒能登入', '再登入一次'],
  ])(
    'calls it what it was asked for as elsewhere (%s)',
    async (isUnnamed, title, failed, again) => {
      function Elsewhere() {
        const { start } = useEngineSignIn(ids.personal, 'cli');
        return (
          <button type="button" onClick={() => start({ isUnnamed })}>
            別處
          </button>
        );
      }
      const { connection, user } = open(
        'offerUnnamed',
        signedOut('cli'),
        undefined,
        undefined,
        <Elsewhere />,
      );
      connection.scenarios.authorizationEnds('failed');
      await user.click(await screen.findByRole('button', { name: '別處' }));
      expect(await screen.findByRole('heading', { name: title })).toBeVisible();
      await agree(user);
      expect(await screen.findByText(failed)).toBeVisible();
      expect(screen.getByRole('button', { name: again })).toBeVisible();
    },
  );

  it('names the account once it is known', async () => {
    const { connection } = open('offerUnnamed', signedOut('cli'));
    await screen.findByRole('button', { name: '用剛才登入的帳號' });
    act(() => connection.scenarios.engines(2, 'offerDesktopOnly'));
    expect(await screen.findByRole('button', { name: DESKTOPS })).toHaveAccessibleDescription(
      'studio@example.com',
    );
    expect(screen.queryByRole('button', { name: '用剛才登入的帳號' })).toBeNull();
  });
});
