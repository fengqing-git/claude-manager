import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import type { MethodName } from '@/ipc/methods';
import { createMockConnection } from '@/ipc/mock';
import type { MockRemoteScenario } from '@/ipc/mock/remote';
import type { PairingQr } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { PhoneRemoteSettings } from './PhoneRemoteSettings';

type Call = (method: MethodName, params: unknown) => Promise<unknown>;

interface Hold {
  method: MethodName;
  until: Promise<void>;
  /** The mock answers at once and only the answer waits, as while a system dialog shows. */
  holdsAnswer?: boolean;
}

/**
 * The settings page, with the QR texts the daemon handed out kept for checking; `hold` keeps
 * one method from reaching the mock, or its answer from coming back, until its promise settles.
 */
function setup(scenario: MockRemoteScenario, hold?: Hold) {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.phoneRemote(scenario);
  const original = connection.client.call.bind(connection.client) as Call;
  const methods: MethodName[] = [];
  const codes: string[] = [];
  vi.spyOn(connection.client, 'call').mockImplementation((async (method, params) => {
    methods.push(method);
    const isHeld = hold?.method === method;
    if (isHeld && !hold.holdsAnswer) await hold.until;
    const result = await original(method, params);
    if (method === 'remote.pairBegin') codes.push((result as PairingQr).qr);
    if (isHeld && hold.holdsAnswer) await hold.until;
    return result;
  }) as typeof connection.client.call);
  const rendered = renderWithProviders(<PhoneRemoteSettings />, { connection });
  const count = (method: MethodName) => methods.filter((name) => name === method).length;
  return { ...rendered, connection, codes, count };
}

/** A promise a test settles when it lets a held method through. */
function held() {
  let release = () => {};
  const until = new Promise<void>((resolve) => {
    release = resolve;
  });
  return { release, until };
}

async function openSheet(user: ReturnType<typeof setup>['user']) {
  await user.click(await screen.findByRole('button', { name: '加入手機' }));
  return screen.findByRole('dialog', { name: '加入手機' });
}

/** Opens the sheet and has the sample phone scan the code once it shows. */
async function scanned({
  user,
  connection,
}: Pick<ReturnType<typeof setup>, 'user' | 'connection'>) {
  const sheet = await openSheet(user);
  await within(sheet).findByRole('img', { name: '加入手機用的 QR 碼' });
  connection.scenarios.phoneScans();
  return sheet;
}

describe('加入手機', () => {
  beforeEach(() => toastQueue.clear());
  afterEach(() => vi.useRealTimers());

  it('shows a QR code with its time left, and never puts its text in the page', async () => {
    const { user, codes, count, unmount } = setup('connected');
    const sheet = await openSheet(user);
    const qr = await within(sheet).findByRole('img', { name: '加入手機用的 QR 碼' });
    expect(qr.querySelector('path')?.getAttribute('d')).toMatch(/^M\d/);
    expect(within(sheet).getByText(/^[12]:\d\d 後失效$/)).not.toHaveAttribute('data-urgent');
    expect(within(sheet).getByText('用手機的 Agent Manager 掃描')).toBeInTheDocument();
    const [code] = codes;
    expect(code?.length).toBeGreaterThan(300);
    expect(document.body.innerHTML).not.toContain(code);
    expect(document.body.innerHTML).not.toContain('CMPAIR1');

    await user.click(within(sheet).getByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await waitFor(() => expect(count('remote.pairCancel')).toBe(1));
    expect(count('remote.pairBegin')).toBe(1);
    unmount();
  });

  it('shows the asking phone with the code both screens show, 拒絕 focused, and pairs it', async () => {
    const { user, connection, unmount } = setup('connected');
    const sheet = await scanned({ user, connection });
    expect(await within(sheet).findByText('「Zoe 的 Pixel」要求配對')).toBeInTheDocument();
    expect(within(sheet).getByText('Android · App 1.0.3')).toBeInTheDocument();
    expect(within(sheet).getByText('確認碼')).toBeInTheDocument();
    expect(within(sheet).getByText('482 913')).toBeInTheDocument();
    expect(within(sheet).getByText('4 8 2 9 1 3')).toHaveClass('visually-hidden');
    expect(within(sheet).getByText('手機上也是這組數字，才按「允許」')).toBeInTheDocument();
    expect(
      within(sheet).getByText('手機顯示「這個 QR 碼已經用過了」或沒有數字，就按「拒絕」'),
    ).toBeInTheDocument();
    // The QR text is gone once a phone used it.
    expect(within(sheet).queryByRole('img')).toBeNull();
    await waitFor(() => expect(within(sheet).getByRole('button', { name: '拒絕' })).toHaveFocus());

    await user.click(within(sheet).getByRole('button', { name: '允許' }));
    expect(await within(sheet).findByText('已加入「Zoe 的 Pixel」')).toBeInTheDocument();
    expect(
      within(sheet).getByText('它可以送訊息、回答核准與提問。要調整，在清單裡點它。'),
    ).toBeInTheDocument();
    await user.click(within(sheet).getByRole('button', { name: '完成' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(await screen.findByRole('button', { name: 'Zoe 的 Pixel' })).toBeInTheDocument();
    unmount();
  });

  it('says on the same page that phones wait for the new engine, and turns it on from there', async () => {
    const { user, connection, unmount } = setup('connected');
    connection.scenarios.chatEngine('off');
    const sheet = await scanned({ user, connection });
    await user.click(await within(sheet).findByRole('button', { name: '允許' }));
    expect(await within(sheet).findByText('已加入「Zoe 的 Pixel」')).toBeInTheDocument();
    const title = await within(sheet).findByText('要讓手機開新對話、傳訊息，請打開新版對話引擎');
    expect(title.nextElementSibling).toHaveTextContent(
      '打開後，之後開啟的對話分頁才會用它；已經開著的分頁，手機只能看、不能傳訊息。這個選項也在「設定 › 進階」。',
    );
    await user.click(within(sheet).getByRole('button', { name: '打開新版對話引擎' }));
    await waitFor(() =>
      expect(within(sheet).queryByText('要讓手機開新對話、傳訊息，請打開新版對話引擎')).toBeNull(),
    );
    expect((await connection.client.call('prefs.get', null)).chatEngine).toBe('daemon');
    // The rest of the page is as it was.
    expect(within(sheet).getByText('已加入「Zoe 的 Pixel」')).toBeInTheDocument();
    expect(within(sheet).getByRole('button', { name: '完成' })).toBeInTheDocument();
    unmount();
  });

  it.each([
    ['on', null],
    ['paused', '伺服器暫停了新版對話引擎'],
  ] as const)('with the engine %s, the page says only what is so', async (engine, said) => {
    const { user, connection, unmount } = setup('connected');
    connection.scenarios.chatEngine(engine);
    const sheet = await scanned({ user, connection });
    await user.click(await within(sheet).findByRole('button', { name: '允許' }));
    expect(await within(sheet).findByText('已加入「Zoe 的 Pixel」')).toBeInTheDocument();
    if (said) expect(await within(sheet).findByText(said)).toBeInTheDocument();
    expect(within(sheet).queryByText('要讓手機開新對話、傳訊息，請打開新版對話引擎')).toBeNull();
    expect(within(sheet).queryByRole('button', { name: '打開新版對話引擎' })).toBeNull();
    unmount();
  });

  it('waits for the system to verify the person before it shows the QR code', async () => {
    const { release, until } = held();
    const { user, unmount } = setup('connected', { method: 'remote.pairBegin', until });
    const sheet = await openSheet(user);
    expect(await within(sheet).findByText('等待系統驗證…')).toBeInTheDocument();
    expect(
      within(sheet).getByText(
        '請在系統視窗用 Touch ID 或這台 Mac 的登入密碼確認是你本人，確認後就會顯示 QR 碼。',
      ),
    ).toBeInTheDocument();
    // The plate keeps its place, and how to scan waits for the code.
    expect(within(sheet).getByRole('img', { name: '正在產生 QR 碼…' })).toBeInTheDocument();
    expect(within(sheet).queryByRole('img', { name: '加入手機用的 QR 碼' })).toBeNull();
    expect(within(sheet).queryByText('用手機的 Agent Manager 掃描')).toBeNull();
    expect(within(sheet).getByRole('button', { name: '取消' })).toBeEnabled();

    release();
    expect(
      await within(sheet).findByRole('img', { name: '加入手機用的 QR 碼' }),
    ).toBeInTheDocument();
    expect(within(sheet).queryByText('等待系統驗證…')).toBeNull();
    expect(within(sheet).getByText('用手機的 Agent Manager 掃描')).toBeInTheDocument();
    unmount();
  });

  it('ends the pairing when closed while the system verifies, and never shows a late code', async () => {
    const { release, until } = held();
    const { user, count, codes, connection, unmount } = setup('connected', {
      method: 'remote.pairBegin',
      until,
      holdsAnswer: true,
    });
    const sheet = await openSheet(user);
    await within(sheet).findByText('等待系統驗證…');
    await user.click(within(sheet).getByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await waitFor(() => expect(count('remote.pairCancel')).toBe(1));
    release();
    await waitFor(() => expect(codes).toHaveLength(1));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(document.body.innerHTML).not.toContain(codes[0]);
    expect((await connection.client.call('remote.status', null)).pairing).toBeUndefined();
    unmount();
  });

  it('makes no code when the verification is cancelled, and makes one on 重試', async () => {
    const { user, connection, codes, unmount } = setup('connected');
    connection.scenarios.presenceAnswers('cancelled');
    const sheet = await openSheet(user);
    expect(await within(sheet).findByText('已取消驗證，沒有做任何更改')).toBeInTheDocument();
    expect(within(sheet).getByText('要加入手機，再按一次「重試」。')).toBeInTheDocument();
    expect(within(sheet).queryByRole('img')).toBeNull();
    expect(within(sheet).queryByText('無法產生 QR 碼')).toBeNull();
    expect(codes).toHaveLength(0);
    expect((await connection.client.call('remote.status', null)).pairing).toBeUndefined();

    const again = within(sheet).getByRole('button', { name: '重試' });
    await waitFor(() => expect(again).toHaveFocus());
    connection.scenarios.presenceAnswers('verified');
    await user.click(again);
    expect(
      await within(sheet).findByRole('img', { name: '加入手機用的 QR 碼' }),
    ).toBeInTheDocument();
    expect(within(sheet).queryByText('已取消驗證，沒有做任何更改')).toBeNull();
    expect(codes).toHaveLength(1);
    unmount();
  });

  it('says why the verification let no code through, and pauses after misses in a row', async () => {
    const { user, connection, count, unmount } = setup('connected');
    connection.scenarios.presenceAnswers('failed');
    const sheet = await openSheet(user);
    expect(await within(sheet).findByText('無法確認是你本人，沒有做任何更改')).toBeInTheDocument();
    expect(
      within(sheet).getByText('請用 Touch ID 或這台 Mac 的登入密碼再試一次。'),
    ).toBeInTheDocument();
    // The footer is drawn anew for every try, so the button is found each time.
    const again = () => within(sheet).getByRole('button', { name: '重試' });
    const outcomes = [
      ['timedOut', '驗證逾時，沒有做任何更改'],
      ['cancelled', '已取消驗證，沒有做任何更改'],
    ] as const;
    for (const [answer, title] of outcomes) {
      connection.scenarios.presenceAnswers(answer);
      await user.click(again());
      expect(await within(sheet).findByText(title)).toBeInTheDocument();
      expect(within(sheet).getByText('要加入手機，再按一次「重試」。')).toBeInTheDocument();
    }
    // Misses in a row pause the next dialog, as the daemon does.
    await user.click(again());
    expect(await within(sheet).findByText('嘗試太多次了')).toBeInTheDocument();
    expect(within(sheet).getByText('請在 30 秒後再試。')).toBeInTheDocument();
    expect(count('remote.pairBegin')).toBe(4);
    expect((await connection.client.call('remote.status', null)).pairing).toBeUndefined();
    unmount();
  });

  it('allows the phone at once, with only the button busy meanwhile', async () => {
    const { release, until } = held();
    const { user, connection, unmount } = setup('connected', {
      method: 'remote.pairAnswer',
      until,
    });
    const sheet = await scanned({ user, connection });
    await user.click(await within(sheet).findByRole('button', { name: '允許' }));
    // Nothing asks the system any more, so the rules about the code stay.
    expect(within(sheet).queryByText('等待系統驗證…')).toBeNull();
    expect(within(sheet).getByText('手機上也是這組數字，才按「允許」')).toBeInTheDocument();
    expect(within(sheet).getByRole('button', { name: '拒絕' })).toBeDisabled();
    expect(within(sheet).getByRole('button', { name: /允許/ })).toHaveAttribute('aria-disabled');
    release();
    expect(await within(sheet).findByText('已加入「Zoe 的 Pixel」')).toBeInTheDocument();
    expect(within(sheet).queryByText('這次沒有經過系統驗證')).toBeNull();
    unmount();
  });

  it('explains that the server paused phone remote, and tries again on 重試', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.phoneRemote('connected');
    const original = connection.client.call.bind(connection.client) as Call;
    let isPaused = true;
    vi.spyOn(connection.client, 'call').mockImplementation((async (method, params) => {
      if (method === 'remote.pairBegin' && isPaused) {
        throw new DaemonError(
          apiError('phone_remote_off', 'phone remote is paused', { retryAfter: '3600' }),
        );
      }
      return original(method, params);
    }) as typeof connection.client.call);
    const { user, unmount } = renderWithProviders(<PhoneRemoteSettings />, { connection });
    const sheet = await openSheet(user);
    expect(await within(sheet).findByText('無法產生 QR 碼')).toBeInTheDocument();
    expect(
      within(sheet).getByText(
        '手機遙控暫停中。Claude Manager 伺服器目前暫停了所有人的手機遙控，暫時無法加入手機或連線。請稍後再試一次。',
      ),
    ).toBeInTheDocument();
    expect(within(sheet).queryByText('等待系統驗證…')).toBeNull();
    isPaused = false;
    await user.click(within(sheet).getByRole('button', { name: '重試' }));
    expect(
      await within(sheet).findByRole('img', { name: '加入手機用的 QR 碼' }),
    ).toBeInTheDocument();
    unmount();
  });

  it('says so when the phone was added without the system verifying the person', async () => {
    const { user, connection, unmount } = setup('connected');
    connection.scenarios.presenceAnswers('unavailable');
    const sheet = await scanned({ user, connection });
    await user.click(await within(sheet).findByRole('button', { name: '允許' }));
    expect(await within(sheet).findByText('已加入「Zoe 的 Pixel」')).toBeInTheDocument();
    expect(within(sheet).getByText('這次沒有經過系統驗證')).toBeInTheDocument();
    expect(
      within(sheet).getByText('這台 Mac 沒有設定登入密碼，所以只用了 App 內的確認。'),
    ).toBeInTheDocument();
    unmount();
  });

  it('refuses the phone when 拒絕 is pressed, closing the sheet', async () => {
    const { user, count, connection, unmount } = setup('connected');
    const sheet = await scanned({ user, connection });
    await user.click(await within(sheet).findByRole('button', { name: '拒絕' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await waitFor(() => expect(count('remote.pairCancel')).toBe(1));
    const status = await connection.client.call('remote.status', null);
    expect(status.phones.map((phone) => phone.name)).not.toContain('Zoe 的 Pixel');
    expect(status.pairing).toBeUndefined();
    unmount();
  });

  it('keeps the window out of screen captures only while the QR code shows', async () => {
    const { user, connection, unmount } = setup('connected');
    const protect = vi.spyOn(connection.host, 'setCaptureProtected');
    const sheet = await openSheet(user);
    await within(sheet).findByRole('img', { name: '加入手機用的 QR 碼' });
    await waitFor(() => expect(protect.mock.calls).toEqual([[true]]));
    connection.scenarios.phoneScans();
    await within(sheet).findByText('「Zoe 的 Pixel」要求配對');
    await waitFor(() => expect(protect.mock.calls).toEqual([[true], [false]]));

    await user.click(within(sheet).getByRole('button', { name: '拒絕' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    const again = await openSheet(user);
    await within(again).findByRole('img', { name: '加入手機用的 QR 碼' });
    await user.click(within(again).getByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(protect.mock.calls).toEqual([[true], [false], [true], [false]]);
    unmount();
  });

  it('points out a phone that signed in to the membership, and signs it out from there', async () => {
    const { user, connection, unmount } = setup('newPhone');
    const sheet = await openSheet(user);
    const notices = await within(sheet).findByRole('region', { name: '提醒' });
    expect(within(notices).getByText('有新的手機登入了你的會員帳戶')).toBeInTheDocument();
    expect(within(notices).getByText(/^「Galaxy S25」 · /)).toBeInTheDocument();
    await within(sheet).findByRole('img', { name: '加入手機用的 QR 碼' });

    await user.click(within(notices).getByRole('button', { name: '移除並讓它登出…' }));
    const confirm = await screen.findByRole('alertdialog', {
      name: '要讓「Galaxy S25」登出你的會員帳戶嗎？',
    });
    expect(within(confirm).getByRole('button', { name: '取消' })).toHaveFocus();
    await user.click(within(confirm).getByRole('button', { name: '移除並讓它登出' }));
    expect(await screen.findByText('已讓它登出你的會員帳戶')).toBeInTheDocument();
    await waitFor(() => expect(within(sheet).queryByRole('region', { name: '提醒' })).toBeNull());
    // The pairing goes on under it.
    expect(within(sheet).getByRole('img', { name: '加入手機用的 QR 碼' })).toBeInTheDocument();
    const status = await connection.client.call('remote.status', null);
    expect(status.notices).toBeUndefined();
    unmount();
  });

  it('keeps the phone when the person says it is theirs', async () => {
    const { user, connection, unmount } = setup('newPhone');
    const sheet = await openSheet(user);
    const notices = await within(sheet).findByRole('region', { name: '提醒' });
    await user.click(within(notices).getByRole('button', { name: '是我的手機' }));
    await waitFor(() => expect(within(sheet).queryByRole('region', { name: '提醒' })).toBeNull());
    expect(screen.queryByRole('alertdialog')).toBeNull();
    const status = await connection.client.call('remote.status', null);
    expect(status.notices).toBeUndefined();
    unmount();
  });

  it('turns the countdown to the warning color in its last seconds', async () => {
    const { user, unmount } = setup('connected');
    const sheet = await openSheet(user);
    await within(sheet).findByRole('img', { name: '加入手機用的 QR 碼' });
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(Date.now() + 110_000);
    await waitFor(
      () =>
        expect(within(sheet).getByText(/^0:\d\d 後失效$/)).toHaveAttribute('data-urgent', 'true'),
      { timeout: 3000 },
    );
    unmount();
  });

  it('lets the code run out and makes a new one', async () => {
    const { user, codes, unmount } = setup('expired');
    const sheet = await openSheet(user);
    expect(await within(sheet).findByText('QR 碼已失效')).toBeInTheDocument();
    expect(within(sheet).queryByRole('img')).toBeNull();
    // An expired code is no longer for scanning: its lines step back, keeping their place.
    expect(within(sheet).getByText('用手機的 Agent Manager 掃描')).toHaveAttribute(
      'data-hidden',
      'true',
    );
    const again = within(sheet).getByRole('button', { name: '重新產生' });
    await waitFor(() => expect(again).toHaveFocus());
    await user.click(again);
    expect(
      await within(sheet).findByRole('img', { name: '加入手機用的 QR 碼' }),
    ).toBeInTheDocument();
    expect(codes).toHaveLength(2);
    expect(codes[0]).not.toBe(codes[1]);
    unmount();
  });

  it('times out a request nobody answers', async () => {
    const { user, connection, unmount } = setup('connected');
    const sheet = await scanned({ user, connection });
    await within(sheet).findByText('「Zoe 的 Pixel」要求配對');
    expect(within(sheet).getByText(/^[12]:\d\d 後逾時$/)).toBeInTheDocument();
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(Date.now() + 121_000);
    expect(await within(sheet).findByText('已逾時')).toBeInTheDocument();
    expect(
      within(sheet).getByText('兩分鐘內沒有回答，這支手機沒有加入。要再加入，請重新產生 QR 碼。'),
    ).toBeInTheDocument();
    expect(within(sheet).getByRole('button', { name: '重新產生' })).toBeInTheDocument();
    unmount();
  });

  it('says so when another phone scanned the same code', async () => {
    const { user, connection, unmount } = setup('conflict');
    const sheet = await scanned({ user, connection });
    expect(await within(sheet).findByText('另一支手機也掃了這個 QR 碼')).toBeInTheDocument();
    expect(within(sheet).getByText('兩支手機都沒有加入，這個 QR 碼已作廢。')).toBeInTheDocument();
    expect(within(sheet).getByRole('button', { name: '重新產生' })).toBeInTheDocument();
    unmount();
  });

  it('says the phone canceled, and starts over with a new code', async () => {
    const { user, connection, codes, unmount } = setup('connected');
    const sheet = await scanned({ user, connection });
    await within(sheet).findByText('「Zoe 的 Pixel」要求配對');
    connection.scenarios.phoneWithdraws();
    expect(await within(sheet).findByText('手機已取消')).toBeInTheDocument();
    expect(
      within(sheet).getByText('手機那邊取消了配對，這個 QR 碼也不能再用。要再加入，請重新產生。'),
    ).toBeInTheDocument();
    expect(within(sheet).queryByRole('button', { name: '允許' })).toBeNull();
    const again = within(sheet).getByRole('button', { name: '重新產生' });
    await waitFor(() => expect(again).toHaveFocus());
    await user.click(again);
    expect(
      await within(sheet).findByRole('img', { name: '加入手機用的 QR 碼' }),
    ).toBeInTheDocument();
    expect(codes).toHaveLength(2);
    unmount();
  });

  it('explains a pairing the keychain could not keep', async () => {
    const { user, connection, unmount } = setup('refused');
    const sheet = await scanned({ user, connection });
    await user.click(await within(sheet).findByRole('button', { name: '允許' }));
    expect(await within(sheet).findByText('無法加入「Zoe 的 Pixel」')).toBeInTheDocument();
    expect(within(sheet).getByRole('button', { name: '重新產生' })).toBeInTheDocument();
    unmount();
  });

  it('turns a refusal to make a code into an explanation with 重試', async () => {
    const { user, connection, unmount } = setup('connected');
    const sheet = await scanned({ user, connection });
    await within(sheet).findByText('「Zoe 的 Pixel」要求配對');
    connection.scenarios.phoneRemote('keychainFailed');
    await user.click(within(sheet).getByRole('button', { name: '拒絕' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    const again = await openSheet(user);
    expect(await within(again).findByText('無法產生 QR 碼')).toBeInTheDocument();
    expect(within(again).getByRole('button', { name: '重試' })).toBeInTheDocument();
    unmount();
  });
});
