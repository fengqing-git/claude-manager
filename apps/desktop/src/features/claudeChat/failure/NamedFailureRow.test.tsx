import { screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection } from '@/ipc/mock';
import type { MockAgyCase } from '@/ipc/mock/agy/cases';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import type { ChatItem } from '../chatModel';
import { useChatStore } from '../chatStore';
import { showChat } from '../chatTestKit';
import { ReadOnlyContext } from '../stopped/readOnly';
import { NamedFailureRow } from './NamedFailureRow';
import { namedFailure } from './namedFailure';

const sendMessage = vi.hoisted(() => vi.fn(async () => true));
vi.mock('../composerSend', async (original) => ({
  ...(await original<typeof import('../composerSend')>()),
  sendMessage,
}));

type Notice = Extract<ChatItem, { kind: 'notice' }>;

const PAGE = 'https://support.google.com/appeal';
const WORDS = 'This service has been disabled in this account for violation of Terms of Service.';
const said = (id: string): ChatItem => ({ kind: 'user', id, text: '繼續', images: [] });
let tab = '';
let dispose = () => {};

beforeEach(() => {
  sendMessage.mockClear();
  tab = useTerminalStore
    .getState()
    .openTab(2, 'claude', '/work', { chat: true, provider: 'antigravity' });
});

afterEach(() => {
  dispose();
  dispose = () => {};
  vi.useRealTimers();
  toastQueue.clear();
  useChatStore.getState().remove(tab);
  useTerminalStore.getState().closeTab(tab);
});

function open(
  which: MockAgyCase,
  params: Record<string, string>,
  { limit, isReadOnly = false, isOld = false, cannotLook = false, detail = WORDS } = {} as {
    limit?: Notice['limit'];
    isReadOnly?: boolean;
    isOld?: boolean;
    cannotLook?: boolean;
    detail?: string;
  },
) {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.agy.play(2, which);
  if (cannotLook) {
    const real = connection.client.call.bind(connection.client);
    connection.client.call = ((method: 'instance.list', params: never) =>
      (method as string) === 'provider.refresh'
        ? Promise.reject(new Error('made up'))
        : real(method, params)) as typeof connection.client.call;
  }
  const call = vi.spyOn(connection.client, 'call');
  const item: Notice = {
    kind: 'notice',
    id: 'e1',
    code: 'turn_error',
    detail,
    params,
    ...(limit ? { limit } : {}),
  };
  const failure = namedFailure(item);
  if (!failure) throw new Error('a cause this version knows');
  showChat(tab, { items: isOld ? [item, said('u2')] : [said('u1'), item] });
  const view = renderWithProviders(
    <ReadOnlyContext.Provider value={isReadOnly}>
      <NamedFailureRow tabId={tab} item={item} failure={failure} />
    </ReadOnlyContext.Provider>,
    { connection },
  );
  dispose = view.unmount;
  const asked = (method: string) =>
    call.mock.calls.filter(([one]) => one === method).map(([, given]) => given);
  return { ...view, asked, connection };
}

const button = (name: string | RegExp) => screen.queryByRole('button', { name });
const TARGET = { instance: ids.personal, provider: 'antigravity' };

describe('a key that was refused', () => {
  const params = { kind: 'key_refused' };

  it('leads to pasting another in one press, and then on from here', async () => {
    const { user } = open('keyRefused', params);
    const replace = await screen.findByRole('button', { name: '更換金鑰' });
    expect(screen.getByRole('alert')).toHaveTextContent(/不接受這把金鑰，這一輪沒有做完。$/);
    replace.focus();
    await user.keyboard('{Enter}');
    const field = await screen.findByLabelText('API 金鑰');
    await waitFor(() => expect(field).toHaveFocus());
    await user.paste('made-up-key-for-tests');
    await user.keyboard('{Enter}');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull(), { timeout: 4000 });
    await user.click(await screen.findByRole('button', { name: '繼續' }));
    expect(screen.getByRole('alert')).toHaveTextContent('因為金鑰不能用，這一輪沒有做完。');
    expect(sendMessage).toHaveBeenCalledExactlyOnceWith(tab, '繼續', []);
    expect(document.body).not.toHaveTextContent('made-up-key-for-tests');
  });

  it('can be replaced in one press where the account goes on with it', async () => {
    const { user } = open('apiKey', params);
    const replace = await screen.findByRole('button', { name: '更換金鑰' });
    expect(screen.getByRole('button', { name: '繼續' })).toBeVisible();
    await user.click(replace);
    const field = await screen.findByLabelText('API 金鑰');
    await waitFor(() => expect(field).toHaveFocus());
    await user.paste('made-up-key-for-tests');
    await user.keyboard('{Enter}');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull(), { timeout: 4000 });
    await waitFor(() => expect(button('更換金鑰')).toBeNull());
    expect(button('繼續')).toBeVisible();
  });

  it('is nothing to replace once somebody signed in instead', async () => {
    open('account', params);
    expect(await screen.findByRole('button', { name: '繼續' })).toBeVisible();
    expect(button('更換金鑰')).toBeNull();
  });

  it('keeps the service’s own words behind a fold', async () => {
    const { user } = open('keyRefused', params, { detail: 'API key not valid.' });
    expect(screen.queryByText('API key not valid.')).toBeNull();
    await user.click(await screen.findByRole('button', { name: '詳細資訊' }));
    expect(screen.getByText('API key not valid.')).toBeVisible();
  });
});

describe('a sign-in that ended', () => {
  it('signs in right there', async () => {
    const { user } = open('ended', { kind: 'signed_out' });
    await user.click(await screen.findByRole('button', { name: '登入' }));
    expect(await screen.findByRole('dialog')).toHaveAccessibleName(/Antigravity/);
    expect(
      screen.getByText('Antigravity 的登入失效了，要重新登入才能接著做。'),
    ).toBeInTheDocument();
  });

  it('signs in where nobody can say how the sign-in stands', async () => {
    open('account', { kind: 'signed_out' }, { cannotLook: true });
    expect(await screen.findByRole('button', { name: '登入' })).toBeVisible();
    expect(button('繼續')).toBeNull();
  });

  it('asks nobody anything in a conversation that is only read', async () => {
    open('ended', { kind: 'signed_out' }, { isReadOnly: true });
    expect(await screen.findByRole('alert')).toBeVisible();
    expect(button(/登入|繼續/)).toBeNull();
  });
});

describe('an account Google suspended', () => {
  const params = { kind: 'suspended', page: PAGE };

  it('says it in Google’s own words, and opens the appeal in the account’s Chrome', async () => {
    const { user, asked } = open('suspended', params);
    await user.click(await screen.findByRole('button', { name: '打開申訴網頁' }));
    expect(screen.getByText(WORDS)).toBeVisible();
    expect(asked('browser.open')).toEqual([{ instance: ids.personal, url: PAGE }]);
    expect(button('繼續')).toBeNull();
  });

  it('goes on once the person says it is back', async () => {
    const { user, asked } = open('suspended', params);
    await user.click(await screen.findByRole('button', { name: '已經恢復，再試一次' }));
    expect(asked('provider.tryAgain')).toEqual([TARGET]);
    await user.click(await screen.findByRole('button', { name: '繼續' }));
    expect(sendMessage).toHaveBeenCalledExactlyOnceWith(tab, '繼續', []);
  });

  it.each([
    ['none', undefined],
    ['somebody else’s', 'https://help.example.com/a'],
  ])(
    'leads to Google’s own page where its words name %s, and says there is one appeal',
    async (_, page) => {
      const { user, asked } = open('suspended', { kind: 'suspended', ...(page ? { page } : {}) });
      const appeal = await screen.findByRole('button', { name: '打開申訴網頁' });
      expect(appeal).toHaveAccessibleDescription(/每個帳號只能申訴一次/);
      await user.click(appeal);
      expect(asked('browser.open')).toEqual([
        { instance: ids.personal, url: 'https://antigravity.google.com/appeal' },
      ]);
    },
  );

  it('offers no appeal from further up', async () => {
    open('suspended', params, { isOld: true });
    expect(await screen.findByText(WORDS)).toBeVisible();
    expect(button(/申訴|恢復|繼續/)).toBeNull();
  });
});

describe('a suspension that somebody else than Google spoke of', () => {
  const params = { kind: 'suspended', page: PAGE };

  it('is in that host’s words, without Google and its appeal', async () => {
    const { user } = open('suspendedOwnAddress', params);
    const back = await screen.findByRole('button', { name: '已經恢復，再試一次' });
    expect(screen.getByRole('alert')).toHaveTextContent(
      'gateway.example.com 說這個帳號已被停用，這一輪沒有做完。',
    );
    expect(screen.getByText('gateway.example.com 的原話')).toBeVisible();
    expect(document.body).not.toHaveTextContent(/Google|申訴/);
    await user.click(back);
    await screen.findByRole('button', { name: '繼續' });
    expect(screen.getByRole('alert')).toHaveTextContent(
      '當時 Personal 的 Antigravity 被停用，這一輪沒有做完。',
    );
  });

  it('offers no appeal where that host names no page either', async () => {
    open('suspendedOwnAddress', { kind: 'suspended' });
    expect(await screen.findByRole('button', { name: '已經恢復，再試一次' })).toBeVisible();
    expect(button(/申訴/)).toBeNull();
  });
});

describe('a quota that is used up', () => {
  const at = Date.parse('2026-12-31T06:35:00Z');
  const limit = { window: null, resetsAt: at };
  const params = { kind: 'usage_limit' };

  it('says when it is back, and names no other account', async () => {
    vi.useFakeTimers({ now: at - 60_000, shouldAdvanceTime: true });
    open('account', params, { limit });
    expect(await screen.findByRole('alert')).toHaveTextContent(
      /^Antigravity 的額度用完了，.*\d+:35 恢復$/,
    );
    expect(button('繼續')).toBeNull();
    expect(document.body).not.toHaveTextContent(/帳號/);
  });

  it('goes on once it is', async () => {
    vi.useFakeTimers({ now: at + 1000, shouldAdvanceTime: true });
    open('account', { ...params, group: 'gemini' }, { limit });
    expect(await screen.findByRole('button', { name: '繼續' })).toBeEnabled();
    expect(screen.getByRole('alert')).toHaveTextContent('Gemini 的額度用完了，現在應該恢復了。');
  });

  it.each([
    [params, 'Antigravity 的額度用完了，沒有說什麼時候恢復。'],
    [{ ...params, group: 'other' }, '其他模型的額度用完了，沒有說什麼時候恢復。'],
    [{ ...params, group: 'gemini' }, 'Gemini 的額度用完了，沒有說什麼時候恢復。'],
  ])('says so where nobody said when: %j', async (given, words) => {
    open('apiKey', given, { limit: { window: null, resetsAt: null } });
    expect(await screen.findByRole('alert')).toHaveTextContent(words);
    expect(screen.queryByText(/恢復了/)).toBeNull();
    expect(await screen.findByRole('button', { name: '繼續' })).toBeEnabled();
  });
});

describe('a service whose answers could not be read', () => {
  const params = { kind: 'kept_retrying' };

  it('says why it was stopped, and what to look at', async () => {
    open('apiKey', params, { detail: '……' });
    expect(await screen.findByRole('alert')).toHaveTextContent(/已經停下來，免得白白消耗用量。$/);
    expect(screen.getByText('可以換一個模型再試。')).toBeVisible();
    expect(button('詳細資訊')).toBeNull();
  });

  it('names the address the key goes to', async () => {
    open('apiKeyOwnAddress', params);
    expect(await screen.findByText(/^先看看 .+ 那邊的服務有沒有問題/)).toBeVisible();
  });
});
