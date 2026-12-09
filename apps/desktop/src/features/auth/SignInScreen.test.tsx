import { act, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { DaemonClient } from '@/ipc/client';
import { apiError, DaemonError } from '@/ipc/errors';
import type { MethodName } from '@/ipc/methods';
import type { MockConnection } from '@/ipc/mock';
import type { MockAuthScenario } from '@/ipc/mock/auth/mockAuth';
import { MOCK_EMAIL_CODE } from '@/ipc/mock/auth/mockAuth';
import { queryKeys } from '@/ipc/queryKeys';
import type {
  AuthStatus,
  SendAuthCode,
  SignInOptions,
  WebSignIn,
  WebSignInMethod,
} from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { SignInScreen } from './SignInScreen';

let tokens = 0;

interface SignInSetup {
  /** The server's switch turned the check off. */
  isTurnstileOff?: boolean;
  /** More scenarios, after `scenario`, before the screen opens. */
  scenarios?: MockAuthScenario[];
  /** Answers `auth.signInOptions` in place of the mock. */
  options?: () => Promise<SignInOptions>;
}

async function renderSignIn(scenario: MockAuthScenario = 'signedOut', setup: SignInSetup = {}) {
  const { createMockConnection } = await import('@/ipc/mock');
  const connection = createMockConnection({ live: false, latency: 0 });
  await connection.client.call('auth.status', null);
  connection.scenarios.auth(scenario);
  if (setup.isTurnstileOff) connection.scenarios.auth('turnstileOff');
  for (const next of setup.scenarios ?? []) connection.scenarios.auth(next);
  const { sent, started } = recordCalls(connection, setup.options);
  const opened = vi.spyOn(connection.host, 'openExternal').mockResolvedValue();
  const status = await connection.client.call('auth.status', null);
  const view = renderWithProviders(<SignInScreen status={status} />, { connection });
  await screen.findByRole('heading', { level: 1, name: 'Claude Manager' });
  return { ...view, status, sent, started, opened };
}

/**
 * Every code asked for and every sign-in started in the browser, as the daemon received them;
 * `options` answers in place of the mock.
 */
function recordCalls(connection: MockConnection, options?: () => Promise<SignInOptions>) {
  const call = connection.client.call.bind(connection.client);
  const sent: SendAuthCode[] = [];
  const started: WebSignInMethod[] = [];
  vi.spyOn(connection.client, 'call').mockImplementation(((method: MethodName, params: never) => {
    if (method === 'auth.sendCode') sent.push(params);
    if (method === 'auth.startWebSignIn')
      started.push((params as { method: WebSignInMethod }).method);
    if (method === 'auth.signInOptions' && options) return options();
    return call(method, params);
  }) as DaemonClient['call']);
  return { sent, started };
}

/** The server's page vouches for a person, from its own frame and origin. */
function passCheck(token = `token-${++tokens}`, origin = window.location.origin) {
  const frame = screen.getByTitle('人機驗證') as HTMLIFrameElement;
  act(() => {
    window.dispatchEvent(
      new MessageEvent('message', {
        data: { type: 'cm-turnstile', token },
        origin,
        source: frame.contentWindow,
      }),
    );
  });
}

/** What the daemon says now; the gate opens once someone is signed in. */
async function authState(view: {
  connection: { client: { call: (method: 'auth.status', params: null) => Promise<AuthStatus> } };
}) {
  return (await view.connection.client.call('auth.status', null)).state;
}

describe('signing in', () => {
  it('sends a code once the person passed the check, then signs in with it', async () => {
    const view = await renderSignIn();
    const { user } = view;
    const email = screen.getByRole('textbox', { name: 'Email' });
    await waitFor(() => expect(email).toHaveFocus());
    expect(screen.getByRole('radio', { name: '登入' })).toBeChecked();

    const frame = screen.getByTitle('人機驗證') as HTMLIFrameElement;
    const src = new URL(frame.src);
    expect(src.searchParams.get('action')).toBe('login');
    expect(src.searchParams.get('lang')).toBe('zh-TW');
    expect(src.searchParams.get('origin')).toBe(window.location.origin);

    const send = screen.getByRole('button', { name: '傳送驗證碼' });
    await user.click(send);
    expect(screen.getByText('請輸入有效的 email')).toBeInTheDocument();
    expect(screen.getByText('請先完成人機驗證')).toBeInTheDocument();

    await user.type(email, 'zoe@example.com');
    // A message from anywhere but the server's page is not a pass.
    passCheck('forged', 'http://evil.example');
    await user.click(send);
    expect(screen.getByText('請先完成人機驗證')).toBeInTheDocument();

    passCheck();
    await user.click(send);
    expect(await screen.findByText('已寄到 zoe@example.com')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /秒後可以重新傳送/ })).toBeDisabled();
    expect(screen.getByRole('button', { name: /秒後可以重新傳送/ })).toHaveTextContent(
      /重新傳送（\d+）/,
    );
    // The check starts over for the next code.
    expect(screen.getByTitle('人機驗證')).not.toBe(frame);

    const code = screen.getByRole('textbox', { name: '驗證碼' });
    await waitFor(() => expect(code).toHaveFocus());
    await user.keyboard(MOCK_EMAIL_CODE);
    await waitFor(async () => expect(await authState(view)).toBe('signedIn'));
    view.unmount();
  });

  it('puts each problem beside its field, with the way out', async () => {
    const view = await renderSignIn();
    const { user } = view;
    const email = screen.getByRole('textbox', { name: 'Email' });
    await user.type(email, 'nobody@example.com');
    passCheck();
    await user.click(screen.getByRole('button', { name: '傳送驗證碼' }));
    expect(await screen.findByText('這個 email 還沒有註冊')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '改為註冊' }));
    expect(screen.getByRole('radio', { name: '註冊' })).toBeChecked();
    expect(email).toHaveValue('nobody@example.com');
    expect(
      new URL((screen.getByTitle('人機驗證') as HTMLIFrameElement).src).searchParams.get('action'),
    ).toBe('register');

    await user.clear(email);
    await user.type(email, 'zoe@example.com');
    passCheck();
    await user.click(screen.getByRole('button', { name: '傳送驗證碼' }));
    expect(await screen.findByText('這個 email 已經註冊過')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '改用登入' }));
    expect(screen.getByRole('radio', { name: '登入' })).toBeChecked();

    passCheck('fail');
    await user.click(screen.getByRole('button', { name: '傳送驗證碼' }));
    expect(await screen.findByText('人機驗證沒有通過')).toBeInTheDocument();

    passCheck();
    await user.click(screen.getByRole('button', { name: '傳送驗證碼' }));
    await screen.findByText('已寄到 zoe@example.com');
    await waitFor(() => expect(screen.getByRole('textbox', { name: '驗證碼' })).toHaveFocus());
    await user.keyboard('000000');
    expect(await screen.findByText('驗證碼不正確')).toBeInTheDocument();
    expect(await authState(view)).toBe('signedOut');
    view.unmount();
  });

  it('counts down when the server asks to wait', async () => {
    const view = await renderSignIn();
    const { user } = view;
    await user.type(screen.getByRole('textbox', { name: 'Email' }), 'zoe@example.com');
    passCheck();
    await user.click(screen.getByRole('button', { name: '傳送驗證碼' }));
    await screen.findByText('已寄到 zoe@example.com');
    // Switching modes forgets the code, but the server still remembers the last one.
    await user.click(screen.getByRole('radio', { name: '註冊' }));
    await user.click(screen.getByRole('radio', { name: '登入' }));
    passCheck();
    await user.click(screen.getByRole('button', { name: '傳送驗證碼' }));
    expect(await screen.findByText(/嘗試次數太多，\d+ 秒後再試/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /秒後可以重新傳送/ })).toBeDisabled();
    view.unmount();
  });
});

describe('registering', () => {
  it('asks for the same as signing in, and registers once the last digit is typed', async () => {
    const view = await renderSignIn();
    const { user } = view;
    const card = screen.getByRole('region', { name: 'Claude Manager' });
    const fields = () => within(card).getAllByRole('textbox').length;
    const before = fields();
    await user.click(screen.getByRole('radio', { name: '註冊' }));
    // Nothing more to fill in: the card keeps its fields, and its height, between the modes.
    expect(fields()).toBe(before);
    expect(screen.queryByRole('textbox', { name: '禮品卡' })).toBeNull();

    await user.type(screen.getByRole('textbox', { name: 'Email' }), 'new@example.com');
    passCheck();
    await user.click(screen.getByRole('button', { name: '傳送驗證碼' }));
    await screen.findByText('已寄到 new@example.com');
    await waitFor(() => expect(screen.getByRole('textbox', { name: '驗證碼' })).toHaveFocus());
    await user.keyboard(MOCK_EMAIL_CODE);
    await waitFor(async () => expect(await authState(view)).toBe('signedIn'));
    const status = await view.connection.client.call('auth.status', null);
    expect(status.user).toMatchObject({ email: 'new@example.com', username: 'new' });
    view.unmount();
  });

  it('says a wrong code beside the code, and registers with the right one', async () => {
    const view = await renderSignIn();
    const { user } = view;
    await user.click(screen.getByRole('radio', { name: '註冊' }));
    await user.type(screen.getByRole('textbox', { name: 'Email' }), 'new@example.com');
    passCheck();
    await user.click(screen.getByRole('button', { name: '傳送驗證碼' }));
    await screen.findByText('已寄到 new@example.com');
    await waitFor(() => expect(screen.getByRole('textbox', { name: '驗證碼' })).toHaveFocus());
    await user.keyboard('000000');
    expect(await screen.findByText('驗證碼不正確')).toBeInTheDocument();
    expect(await authState(view)).toBe('signedOut');

    // The button tries the same code again; the code stays selected for typing over it.
    await user.click(screen.getByRole('button', { name: '註冊' }));
    expect(await screen.findByText('驗證碼不正確')).toBeInTheDocument();
    expect(await authState(view)).toBe('signedOut');
    await waitFor(() => expect(screen.getByRole('textbox', { name: '驗證碼' })).toHaveFocus());
    await user.keyboard(MOCK_EMAIL_CODE);
    await waitFor(async () => expect(await authState(view)).toBe('signedIn'));
    view.unmount();
  });
});

describe('without the server', () => {
  it('says so instead of the form, and tries again on request', async () => {
    const view = await renderSignIn('signedOutOffline');
    const { user } = view;
    expect(view.status.offlineSince).toBeDefined();
    expect(screen.getByText('連不上 Claude Manager 伺服器')).toBeInTheDocument();
    expect(screen.queryByTitle('人機驗證')).toBeNull();
    expect(screen.queryByRole('textbox', { name: 'Email' })).toBeNull();
    await user.click(screen.getByRole('button', { name: '重試' }));
    expect(await screen.findByText('仍然連不上')).toBeInTheDocument();
    const card = screen.getByRole('region', { name: 'Claude Manager' });
    expect(within(card).getByRole('heading', { level: 1 })).toHaveTextContent('Claude Manager');
    view.unmount();
  });
});

describe('after the server ended the sign-in', () => {
  it('says why above the form, and that the paired phones are added again after signing in', async () => {
    const view = await renderSignIn('endedByServer');
    const notice = screen.getByRole('region', { name: '這台電腦已被登出' });
    expect(
      within(notice).getByText(/登入資料更新到一半被打斷.*伺服器為了安全結束了這次登入/),
    ).toBeInTheDocument();
    expect(within(notice).getByText('配對的 2 支手機也一起登出了。')).toBeInTheDocument();
    expect(notice).toHaveTextContent('重新登入後，到「設定 › 手機」重新加入。');
    // The form is right there to sign in again.
    expect(screen.getByRole('textbox', { name: 'Email' })).toBeInTheDocument();
    view.unmount();
  });

  it('says nothing of it on a plain sign-in screen', async () => {
    const view = await renderSignIn('signedOut');
    expect(view.status.ended).toBeUndefined();
    expect(screen.queryByRole('region', { name: '這台電腦已被登出' })).toBeNull();
    view.unmount();
  });
});

describe('with the check switched off on the server', () => {
  it('shows no check and sends the code without a token', async () => {
    const view = await renderSignIn('signedOut', { isTurnstileOff: true });
    const { user, sent } = view;
    expect(screen.queryByTitle('人機驗證')).toBeNull();
    expect(screen.queryByText('正在載入人機驗證…')).toBeNull();

    const send = screen.getByRole('button', { name: '傳送驗證碼' });
    await user.click(send);
    expect(screen.getByText('請輸入有效的 email')).toBeInTheDocument();
    expect(screen.queryByText('請先完成人機驗證')).toBeNull();

    await user.type(screen.getByRole('textbox', { name: 'Email' }), 'zoe@example.com');
    await user.click(send);
    expect(await screen.findByText('已寄到 zoe@example.com')).toBeInTheDocument();
    expect(sent).toEqual([{ email: 'zoe@example.com', purpose: 'login', turnstileToken: '' }]);
    expect(screen.queryByText('請先完成人機驗證')).toBeNull();
    expect(screen.queryByTitle('人機驗證')).toBeNull();

    await waitFor(() => expect(screen.getByRole('textbox', { name: '驗證碼' })).toHaveFocus());
    await user.keyboard(MOCK_EMAIL_CODE);
    await waitFor(async () => expect(await authState(view)).toBe('signedIn'));
    view.unmount();
  });

  it('brings the check back when the server asks for it again, without an error', async () => {
    const view = await renderSignIn('signedOut', { isTurnstileOff: true });
    const { user, sent, connection } = view;
    // An administrator switches it back on while the screen is open.
    connection.scenarios.auth('turnstileOff');
    await user.type(screen.getByRole('textbox', { name: 'Email' }), 'zoe@example.com');
    await user.click(screen.getByRole('button', { name: '傳送驗證碼' }));

    const frame = await screen.findByTitle('人機驗證');
    expect(screen.queryByText('人機驗證沒有通過')).toBeNull();
    expect(screen.queryByText('請先完成人機驗證')).toBeNull();
    expect(screen.queryByText(/已寄到/)).toBeNull();
    expect(screen.queryByRole('alert')).toBeNull();
    // Once the widget is there, it is where the person goes next.
    passCheck();
    await waitFor(() => expect(frame).toHaveFocus());

    await user.click(screen.getByRole('button', { name: '傳送驗證碼' }));
    expect(await screen.findByText('已寄到 zoe@example.com')).toBeInTheDocument();
    expect(sent.map((request) => request.turnstileToken)).toEqual(['', `token-${tokens}`]);
    view.unmount();
  });

  it('waits for the answer when the code is asked for before it came', async () => {
    let answer: (options: SignInOptions) => void = () => {};
    const options = () =>
      new Promise<SignInOptions>((resolve) => {
        answer = resolve;
      });
    const view = await renderSignIn('signedOut', { isTurnstileOff: true, options });
    const { user, sent } = view;
    // A slow answer: the card shows without the check, rather than with it for a moment.
    expect(screen.queryByTitle('人機驗證')).toBeNull();
    await user.type(screen.getByRole('textbox', { name: 'Email' }), 'zoe@example.com');
    const send = screen.getByRole('button', { name: '傳送驗證碼' });
    await user.click(send);
    expect(send).toHaveAttribute('data-pending', 'true');
    expect(sent).toEqual([]);

    act(() =>
      answer({ turnstile: false, methods: { github: false, google: false, passkey: false } }),
    );
    expect(await screen.findByText('已寄到 zoe@example.com')).toBeInTheDocument();
    expect(sent).toEqual([{ email: 'zoe@example.com', purpose: 'login', turnstileToken: '' }]);
    expect(screen.queryByTitle('人機驗證')).toBeNull();
    view.unmount();
  });
});

describe('when the server cannot say whether it asks for the check', () => {
  it('shows the check, as before the switch existed', async () => {
    const options = () =>
      Promise.reject(new DaemonError(apiError('disconnected', 'the daemon went away')));
    const view = await renderSignIn('signedOut', { isTurnstileOff: true, options });
    const { user } = view;
    await screen.findByTitle('人機驗證');
    await user.type(screen.getByRole('textbox', { name: 'Email' }), 'zoe@example.com');
    await user.click(screen.getByRole('button', { name: '傳送驗證碼' }));
    expect(screen.getByText('請先完成人機驗證')).toBeInTheDocument();
    passCheck();
    await user.click(screen.getByRole('button', { name: '傳送驗證碼' }));
    expect(await screen.findByText('已寄到 zoe@example.com')).toBeInTheDocument();
    view.unmount();
  });
});

/** As the daemon would say it after the browser came back, for problems no scenario makes. */
function failWith(view: Awaited<ReturnType<typeof renderSignIn>>, webSignIn: WebSignIn) {
  act(() => {
    view.queryClient.setQueryData<AuthStatus>(queryKeys.auth, (status) =>
      status ? { ...status, webSignIn } : status,
    );
  });
}

describe('signing in in the browser', () => {
  it('offers the ways the server names under the form, in their order', async () => {
    const view = await renderSignIn();
    const group = screen.getByRole('group', { name: '其他登入方式' });
    expect(
      within(group)
        .getAllByRole('button')
        .map((button) => button.textContent),
    ).toEqual(['使用 GitHub 登入', '使用 Google 登入', '使用 Passkey 登入']);
    expect(group).toHaveTextContent('或');
    // The form keeps the focus it always had.
    await waitFor(() => expect(screen.getByRole('textbox', { name: 'Email' })).toHaveFocus());
    view.unmount();
  });

  it('shows neither the divider nor the buttons when the server names none', async () => {
    const view = await renderSignIn('signedOut', { scenarios: ['webSignInUnknown'] });
    await waitFor(() => expect(screen.queryByRole('group', { name: '其他登入方式' })).toBeNull());
    expect(screen.queryByText('或')).toBeNull();
    expect(screen.queryByRole('button', { name: '使用 GitHub 登入' })).toBeNull();
    view.unmount();
  });

  it('opens the page in the browser and signs in once it comes back', async () => {
    const view = await renderSignIn();
    await view.user.click(screen.getByRole('button', { name: '使用 GitHub 登入' }));
    expect(view.started).toEqual(['github']);
    await waitFor(() => expect(view.opened).toHaveBeenCalledTimes(1));
    expect(new URL(view.opened.mock.calls[0]?.[0] ?? '').searchParams.get('method')).toBe('github');
    await waitFor(async () => expect(await authState(view)).toBe('signedIn'));
    view.unmount();
  });

  it('waits in place of the form, can open the page again, and stops on 取消', async () => {
    const view = await renderSignIn('signedOut', { scenarios: ['webSignInWaits'] });
    const { user } = view;
    await user.type(screen.getByRole('textbox', { name: 'Email' }), 'zoe@example.com');
    await user.click(screen.getByRole('button', { name: '使用 Google 登入' }));

    expect(await screen.findByRole('status')).toHaveTextContent('請在瀏覽器完成登入…');
    expect(screen.getByText('選擇 Google 帳戶後，這裡會自動繼續。')).toBeInTheDocument();
    expect(screen.queryByRole('textbox', { name: 'Email' })).toBeNull();
    const cancel = screen.getByRole('button', { name: '取消' });
    await waitFor(() => expect(cancel).toHaveFocus());
    expect(cancel).toHaveAccessibleDescription(/請在瀏覽器完成登入…/);

    await user.click(screen.getByRole('button', { name: '重新開啟瀏覽器' }));
    expect(view.opened).toHaveBeenCalledTimes(2);
    expect(view.opened.mock.calls[1]?.[0]).toBe(view.opened.mock.calls[0]?.[0]);
    expect(view.started).toEqual(['google']);

    await user.click(screen.getByRole('button', { name: '取消' }));
    // Back where it started, with what was typed.
    await waitFor(() =>
      expect(screen.getByRole('button', { name: '使用 Google 登入' })).toHaveFocus(),
    );
    expect(screen.getByRole('textbox', { name: 'Email' })).toHaveValue('zoe@example.com');
    const status = await view.connection.client.call('auth.status', null);
    expect(status.webSignIn).toBeUndefined();
    view.unmount();
  });

  it('stops waiting on Esc', async () => {
    const view = await renderSignIn('signedOut', { scenarios: ['webSignInWaits'] });
    await view.user.click(screen.getByRole('button', { name: '使用 Passkey 登入' }));
    await waitFor(() => expect(screen.getByRole('button', { name: '取消' })).toHaveFocus());
    await view.user.keyboard('{Escape}');
    await waitFor(() =>
      expect(screen.getByRole('button', { name: '使用 Passkey 登入' })).toHaveFocus(),
    );
    view.unmount();
  });

  it('says why it failed in words, and tries again first', async () => {
    const view = await renderSignIn('signedOut', { scenarios: ['webSignInDenied'] });
    const { user, connection } = view;
    await user.click(screen.getByRole('button', { name: '使用 Google 登入' }));
    expect(await screen.findByText('無法使用 Google 登入')).toBeInTheDocument();
    expect(screen.getByText('已在瀏覽器取消登入。')).toBeInTheDocument();
    expect(screen.queryByText(/access_denied/)).toBeNull();
    const retry = screen.getByRole('button', { name: '再試一次' });
    await waitFor(() => expect(retry).toHaveFocus());
    expect(retry).toHaveAccessibleDescription('無法使用 Google 登入 已在瀏覽器取消登入。');

    connection.scenarios.auth('webSignInDenied');
    await user.click(retry);
    expect(view.started).toEqual(['google', 'google']);
    await waitFor(async () => expect(await authState(view)).toBe('signedIn'));
    view.unmount();
  });

  it('goes back to every way of signing in from a failure', async () => {
    const view = await renderSignIn('signedOut', { scenarios: ['webSignInDenied'] });
    const { user } = view;
    await user.click(screen.getByRole('button', { name: '使用 GitHub 登入' }));
    await user.click(await screen.findByRole('button', { name: '改用其他方式登入' }));
    expect(await screen.findByRole('textbox', { name: 'Email' })).toBeVisible();
    await waitFor(() =>
      expect(screen.getByRole('button', { name: '使用 GitHub 登入' })).toHaveFocus(),
    );
    view.unmount();
  });

  it('names each problem, and offers no retry to a disabled membership', async () => {
    const view = await renderSignIn();
    failWith(view, { method: 'github', state: 'failed', problem: 'no_verified_email' });
    expect(
      await screen.findByText(
        '這個 GitHub 帳戶沒有已驗證的 email。請先到 GitHub 驗證 email，再試一次。',
      ),
    ).toBeInTheDocument();
    failWith(view, { method: 'passkey', state: 'failed', problem: 'timed_out' });
    expect(
      await screen.findByText('10 分鐘內沒有在瀏覽器完成登入，請再試一次。'),
    ).toBeInTheDocument();
    failWith(view, { method: 'google', state: 'failed', problem: 'account_banned' });
    expect(await screen.findByText('這個會員帳戶已停用，請聯絡客服。')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '再試一次' })).toBeNull();
    await waitFor(() => expect(screen.getByRole('button', { name: '返回' })).toHaveFocus());
    view.unmount();
  });

  it('after a restart, opens a fresh page for a sign-in that still waits', async () => {
    const { createMockConnection } = await import('@/ipc/mock');
    const connection = createMockConnection({ live: false, latency: 0 });
    await connection.client.call('auth.status', null);
    connection.scenarios.auth('signedOut');
    connection.scenarios.auth('webSignInWaits');
    await connection.client.call('auth.startWebSignIn', { method: 'github' });
    const opened = vi.spyOn(connection.host, 'openExternal').mockResolvedValue();
    const status = await connection.client.call('auth.status', null);
    const view = renderWithProviders(<SignInScreen status={status} />, { connection });

    expect(await screen.findByRole('status')).toHaveTextContent('請在瀏覽器完成登入…');
    await view.user.click(screen.getByRole('button', { name: '重新開啟瀏覽器' }));
    await waitFor(() => expect(opened).toHaveBeenCalledTimes(1));
    expect((await connection.client.call('auth.status', null)).webSignIn).toEqual({
      method: 'github',
      state: 'waiting',
    });
    view.unmount();
  });
});
