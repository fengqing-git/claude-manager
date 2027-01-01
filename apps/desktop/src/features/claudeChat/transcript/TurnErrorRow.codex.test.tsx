// A turn of a Codex conversation that ended with its sign-in, or with more than it reads at once.
// Claude's sign-in is the account's other one: how that one stands changes nothing here.
import { screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { apiError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import type { MockCodexCase } from '@/ipc/mock/codex/cases';
import type { MockEngineCase } from '@/ipc/mock/engines';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { ChatItem } from '../chatModel';
import { useChatStore } from '../chatStore';
import { showChat } from '../chatTestKit';
import { ReadOnlyContext } from '../stopped/readOnly';
import { NoticeRow } from './SystemRows';

const sendMessage = vi.hoisted(() => vi.fn(async () => true));
vi.mock('../composerSend', async (original) => ({
  ...(await original<typeof import('../composerSend')>()),
  sendMessage,
}));

const REFUSED = 'API Error: 401 · Not logged in';
const said = (id: string): ChatItem => ({ kind: 'user', id, text: '繼續', images: [] });
let tab = '';
let dispose = () => {};

beforeEach(() => {
  sendMessage.mockClear();
  tab = useTerminalStore
    .getState()
    .openTab(2, 'claude', '/work', { chat: true, provider: 'codex' });
});

afterEach(() => {
  dispose();
  dispose = () => {};
  useChatStore.getState().remove(tab);
  useTerminalStore.getState().closeTab(tab);
});

function open(
  codex: MockCodexCase,
  {
    claude = 'both' as MockEngineCase,
    detail = REFUSED,
    isReadOnly = false,
    isOld = false,
    reads = 'answered' as 'answered' | 'awaited' | 'failed',
  } = {},
) {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.engines(2, claude);
  connection.scenarios.codex.play(2, codex);
  const call = connection.client.call.bind(connection.client);
  const calls = vi.spyOn(connection.client, 'call');
  if (reads !== 'answered') {
    const read = () =>
      reads === 'awaited'
        ? new Promise<never>(() => {})
        : Promise.reject(apiError('codex_server_failed', 'it is starting again'));
    calls.mockImplementation(async (method, params) =>
      method === 'codex.refresh' ? read() : call(method, params as never),
    );
  }
  const item: ChatItem = { kind: 'notice', id: 'e1', code: 'turn_error', detail };
  showChat(tab, { items: isOld ? [item, said('u2')] : [said('u1'), item] });
  const view = renderWithProviders(
    <ReadOnlyContext.Provider value={isReadOnly}>
      <NoticeRow tabId={tab} item={item} />
    </ReadOnlyContext.Provider>,
    { connection },
  );
  dispose = view.unmount;
  return { ...view, asked: () => calls.mock.calls.map(([method]) => method as string) };
}

const signIn = () => screen.queryByRole('button', { name: '登入' });
const goOn = () => screen.queryByRole('button', { name: '繼續' });
const NEEDED = 'Codex 的登入失效了，要重新登入才能接著做。';
const PAST = '因為 Codex 的登入失效，這一輪沒有做完。';

describe('a turn of Codex’s that ended with its sign-in', () => {
  it.each([
    ['signed out while Claude is signed in', 'signedOut', 'cliOnly'],
    ['no longer good while Claude is signed in', 'ended', 'cliOnly'],
    ['signed out, and so is Claude', 'signedOut', 'cliEnded'],
    ['not in the copy the account came from', 'leftBehind', 'cliOnly'],
  ] as const)('signs in to Codex right there, then goes on: %s', async (_, codex, claude) => {
    const { user, asked } = open(codex, { claude });
    await user.click(await screen.findByRole('button', { name: '登入' }));
    expect(screen.getByText(NEEDED)).toBeInTheDocument();
    expect(await screen.findByRole('dialog')).toHaveAccessibleName(/的 Codex$/);
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull(), { timeout: 4000 });
    await user.click(await screen.findByRole('button', { name: '繼續' }));
    expect(signIn()).toBeNull();
    expect(screen.getByRole('alert')).toHaveTextContent(PAST);
    expect(sendMessage).toHaveBeenCalledExactlyOnceWith(tab, '繼續', []);
    expect(asked()).not.toContain('engine.refresh');
  });

  it('puts a sign-in in the place of a key that was refused', async () => {
    const { user } = open('signedInKey');
    await user.click(await screen.findByRole('button', { name: '登入' }));
    expect(goOn()).toBeNull();
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull(), { timeout: 4000 });
    expect(await screen.findByRole('button', { name: '繼續' })).toBeEnabled();
  });

  const answered = (status: string, words = 'made up') =>
    `unexpected status ${status}: ${words}, url: http://127.0.0.1:8123/v1/responses`;
  const SERVICE =
    '你設定的服務沒有接受金鑰，這一輪沒有做完。請檢查 ~/.codex 裡 config.toml 或 auth.json 寫的金鑰。';

  it.each([
    [`API Error: 401 · ${answered('401 Unauthorized')}`, SERVICE],
    // In words Codex has for its own sign-in too.
    [answered('401 Unauthorized', 'Not logged in'), SERVICE],
    [`API Error: 401 · ${answered('401 Unauthorized', 'please sign in again')}`, SERVICE],
    [
      'Access blocked by Cloudflare. This usually happens when connecting from a restricted region (status 403 Forbidden)',
      '請求被拒絕了，多半是網路所在的地區不受支援，這一輪沒有做完。請檢查這個帳號用的網路或代理。',
    ],
    [
      answered('403 Forbidden'),
      '服務拒絕了這次請求，這一輪沒有做完。請檢查 ~/.codex 裡 config.toml 或 auth.json 寫的金鑰，也看看那個服務的餘額、權限和支援的地區。',
    ],
  ])(
    'says where to mend the key of a service of its own, and goes on: %s',
    async (detail, words) => {
      const { user } = open('ownService', { detail });
      await waitFor(() => expect(screen.getByRole('alert')).toHaveTextContent(words));
      expect(signIn()).toBeNull();
      await user.click(screen.getByRole('button', { name: '繼續' }));
      expect(sendMessage).toHaveBeenCalledExactlyOnceWith(tab, '繼續', []);
    },
  );

  it('blames no service set since for a sign-in that ended', async () => {
    open('ownService', {
      detail:
        'API Error: 401 · Your access token could not be refreshed because your refresh token has expired. Please log out and sign in again.',
    });
    expect(await screen.findByRole('button', { name: '繼續' })).toBeEnabled();
    expect(screen.getByRole('alert')).toHaveTextContent(PAST);
    expect(signIn()).toBeNull();
  });

  it.each(['signedIn', 'signedInKey'] as const)(
    'shows a refusal of OpenAI’s as it came: %s',
    async (codex) => {
      const { queryClient } = open(codex, { detail: answered('403 Forbidden') });
      await waitFor(() => expect(queryClient.isFetching()).toBe(0));
      expect(await screen.findByRole('alert')).toHaveTextContent(
        '這一輪因錯誤結束：unexpected status 403 Forbidden',
      );
      expect(signIn()).toBeNull();
    },
  );

  it('says where a variable goes that a conversation cannot read', async () => {
    const { user } = open('ownService', { detail: 'Missing environment variable: `RELAY_KEY`.' });
    expect(await screen.findByRole('alert')).toHaveTextContent(
      '對話讀不到環境變數 RELAY_KEY，這一輪沒有做完。它如果只寫在 ~/.bashrc，請也寫進 ~/.profile，再重新啟動這個帳號。',
    );
    expect(signIn()).toBeNull();
    expect(goOn()).toBeNull();
    await user.click(screen.getByRole('button', { name: '詳細資訊' }));
    expect(screen.getByText('Missing environment variable: `RELAY_KEY`.')).toBeVisible();
  });

  it('goes on at once where somebody signed in elsewhere', async () => {
    open('signedIn');
    expect(await screen.findByRole('button', { name: '繼續' })).toBeEnabled();
    expect(screen.getByRole('alert')).toHaveTextContent(PAST);
    expect(signIn()).toBeNull();
  });

  it.each(['signedIn', 'unread'] as const)(
    'offers nothing before the sign-in was read after the failure: %s',
    async (codex) => {
      const { asked } = open(codex, { reads: 'awaited' });
      await waitFor(() => expect(asked()).toContain('codex.refresh'));
      expect(screen.getByText(NEEDED)).toBeInTheDocument();
      expect(screen.queryByRole('button', { name: /登入|繼續|終端機/ })).toBeNull();
    },
  );

  it.each(['signedIn', 'unread'] as const)(
    'signs in where how it stands could not be read, then goes on: %s',
    async (codex) => {
      const { user } = open(codex, { reads: 'failed' });
      await user.click(await screen.findByRole('button', { name: '登入' }));
      expect(screen.getByText(NEEDED)).toBeInTheDocument();
      expect(goOn()).toBeNull();
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull(), { timeout: 4000 });
      expect(await screen.findByRole('button', { name: '繼續' })).toBeEnabled();
      expect(signIn()).toBeNull();
    },
  );

  it.each([
    ['the conversation is only read here', 'signedOut', { isReadOnly: true }, NEEDED],
    ['more was said since', 'signedOut', { isOld: true }, NEEDED],
    ['more was said since, signed in again', 'signedIn', { isOld: true }, PAST],
    [
      'it is only read here and could not be looked at',
      'signedIn',
      { isReadOnly: true, reads: 'failed' },
      NEEDED,
    ],
  ] as const)('has nothing to press while %s', async (_, codex, options, words) => {
    const { queryClient } = open(codex, options);
    await waitFor(() => expect(screen.getByRole('alert')).toHaveTextContent(words));
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    expect(screen.queryByRole('button', { name: /登入|繼續|終端機/ })).toBeNull();
  });

  it('speaks of its own program where a certificate is not trusted', async () => {
    open('signedIn', {
      detail: 'API Error: Unable to connect to API: SSL certificate has expired',
    });
    expect(await screen.findByRole('alert')).toHaveTextContent(
      '這個網路用了 Codex 不信任的憑證，連不上 Codex，這一輪沒有做完。',
    );
  });
});

it('says what to do about a conversation that is too long, /compact first', async () => {
  open('signedIn', { detail: 'Prompt is too long · ran out of room in the context window' });
  expect(await screen.findByRole('alert')).toHaveTextContent(
    '這一輪沒有做完。可以送出 /compact 壓縮對話再繼續，也可以新增一段對話，或把訊息寫短一點再試一次。',
  );
  // The same words again would be too long again.
  expect(goOn()).toBeNull();
});
