import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { AccountSettingsNavigation } from '@/features/accounts/accountSettingsNavigation';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import type { MockAgyCase } from '@/ipc/mock/agy/cases';
import { useInstanceById } from '@/ipc/queries';
import type { Language } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { AgySettingsGroup } from './AgySettingsGroup';

const KEY = 'made-up-key-for-tests';
const TARGET = { instance: ids.personal, provider: 'antigravity' };
const CODE_WAYS: ReadonlySet<string> = new Set(['codeWrong', 'signInSlow']);

function Group() {
  const view = useInstanceById(ids.personal);
  return view ? <AgySettingsGroup view={view} head={<h3>Antigravity</h3>} /> : null;
}

let dispose = () => {};
afterEach(() => {
  dispose();
  dispose = () => {};
  toastQueue.clear();
  vi.restoreAllMocks();
});

async function open(
  which: MockAgyCase,
  {
    prepare,
    language,
  }: { prepare?: (connection: MockConnection) => void; language?: Language } = {},
) {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.agy.play(2, which);
  prepare?.(connection);
  const call = vi.spyOn(connection.client, 'call');
  const view = renderWithProviders(<Group />, { connection, ...(language ? { language } : {}) });
  dispose = view.unmount;
  await screen.findByRole('heading', { name: 'Antigravity' });
  return { ...view, call, connection };
}

const callsOf = (call: Awaited<ReturnType<typeof open>>['call'], method: string) =>
  call.mock.calls.filter(([asked]) => asked === method).map(([, params]) => params);
const button = (name: string | RegExp) => screen.findByRole('button', { name });

describe('signing in with an API key', () => {
  it('comes first, and is done with the keyboard alone', async () => {
    const { user, call } = await open('signedOut');
    const [first, second] = [await button('貼上金鑰'), await button(/^Google 帳號.*登入/)];
    expect(first.compareDocumentPosition(second)).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
    first.focus();
    await user.keyboard('{Enter}');
    const field = await screen.findByLabelText('API 金鑰');
    await waitFor(() => expect(field).toHaveFocus());
    await user.paste(`  ${KEY}\n`);
    await user.keyboard('{Enter}');
    expect(await screen.findByText('存了一把金鑰 · 直連 Google')).toBeVisible();
    expect(callsOf(call, 'provider.signIn')).toEqual([
      { ...TARGET, way: { kind: 'apiKey', key: KEY } },
    ]);
    await waitFor(() => expect(screen.queryByLabelText('API 金鑰')).toBeNull());
    expect(await button('更換金鑰')).toHaveFocus();
    // The same words as at the head of its settings, and as the other agents have for it.
    expect(screen.getByText('用 API 登入')).toBeVisible();
    expect(screen.queryByText('API 金鑰')).toBeNull();
  });

  it('says first what it costs, that a limit helps, and who can read it', async () => {
    const { user } = await open('signedOut');
    await user.click(await button('貼上金鑰'));
    const facts = within(await screen.findByRole('list', { name: '貼上之前' }));
    expect(facts.getAllByRole('listitem').map((each) => each.textContent)).toEqual([
      '按用量付費，費用算在這把金鑰上。',
      '建議先替它設一個花費上限。',
      'Antigravity 在沙箱裡執行的指令讀得到它。',
    ]);
  });

  it('goes to an address of one’s own, whose host is said before and after', async () => {
    const { user, call } = await open('signedOut');
    await user.click(await button('貼上金鑰'));
    await user.type(await screen.findByLabelText('API 金鑰'), KEY);
    expect(screen.getByText('不填就直連 Google')).toBeVisible();
    await user.type(
      screen.getByLabelText('自訂網址（可以不填）'),
      'https://gateway.example.com/g/',
    );
    expect(screen.getByText('金鑰和對話會送到 gateway.example.com')).toBeVisible();
    await user.click(await button('儲存金鑰'));
    expect(await screen.findByText('存了一把金鑰 · 送到 gateway.example.com')).toBeVisible();
    expect(callsOf(call, 'provider.signIn')).toEqual([
      { ...TARGET, way: { kind: 'apiKey', key: KEY, baseUrl: 'https://gateway.example.com/g' } },
    ]);
  });

  it.each([
    ['', '', '先貼上金鑰'],
    ['two words', '', '中間有空格或換行，請重新複製'],
    [KEY, 'http://gateway.example.com', '請用 https://；http:// 只能用在 127.0.0.1 和 localhost'],
  ])(
    'says at the field what is wrong with %j and %j, and sends nothing',
    async (key, address, said) => {
      const { user, call } = await open('signedOut');
      await user.click(await button('貼上金鑰'));
      const field = await screen.findByLabelText('API 金鑰');
      await user.click(field);
      if (key) await user.paste(key);
      const other = screen.getByLabelText('自訂網址（可以不填）');
      if (address) await user.type(other, address);
      await user.click(await button('儲存金鑰'));
      expect(await screen.findByText(said)).toBeVisible();
      expect(address ? other : field).toHaveFocus();
      expect(callsOf(call, 'provider.signIn')).toEqual([]);
    },
  );

  it('keeps what is typed where it could not be stored, and says so', async () => {
    const { user } = await open('signedOut', {
      prepare: ({ scenarios }) => scenarios.agy.signInEnds('keyNotSaved'),
    });
    await user.click(await button('貼上金鑰'));
    await user.type(await screen.findByLabelText('API 金鑰'), KEY);
    await user.click(await button('儲存金鑰'));
    expect(await screen.findByText('金鑰沒有儲存')).toBeVisible();
    expect(screen.getByLabelText('API 金鑰')).toHaveValue(KEY);
  });

  it('is put away with Escape, without the settings around it, back at its button', async () => {
    const { user } = await open('signedOut');
    const outside = vi.fn();
    document.addEventListener('keydown', outside);
    await user.click(await button('貼上金鑰'));
    await user.type(await screen.findByLabelText('API 金鑰'), KEY);
    outside.mockClear();
    await user.keyboard('{Escape}');
    document.removeEventListener('keydown', outside);
    expect(outside).not.toHaveBeenCalled();
    expect(await button('貼上金鑰')).toHaveFocus();
    await user.click(await button('貼上金鑰'));
    expect(await screen.findByLabelText('API 金鑰')).toHaveValue('');
  });

  it('leaves the key nowhere: not on the page, in what is kept, in the address, or in a log', async () => {
    const logs = (['log', 'info', 'warn', 'error', 'debug'] as const).map((level) =>
      vi.spyOn(console, level),
    );
    const { user, queryClient, container } = await open('signedOut');
    await user.click(await button('貼上金鑰'));
    await user.type(await screen.findByLabelText('API 金鑰'), KEY);
    // The field hides it while it is there.
    expect(screen.getByLabelText('API 金鑰')).toHaveAttribute('type', 'password');
    await user.click(await button('儲存金鑰'));
    await screen.findByText('存了一把金鑰 · 直連 Google');
    await waitFor(() => expect(screen.queryByLabelText('API 金鑰')).toBeNull());

    const kept = [
      ...queryClient.getQueryCache().getAll(),
      ...queryClient.getMutationCache().getAll(),
    ].map(({ state }) => JSON.stringify(state));
    // Else what follows would find nothing in nothing.
    expect(kept.join()).toContain('"apiKey"');
    expect(kept.join()).not.toContain(KEY);
    const fields = [...document.querySelectorAll('input')].map(({ value }) => value);
    expect(fields.join()).not.toContain(KEY);
    expect(container.ownerDocument.documentElement.outerHTML).not.toContain(KEY);
    expect(JSON.stringify({ ...localStorage, ...sessionStorage })).not.toContain(KEY);
    expect(window.location.href).not.toContain(KEY);
    for (const log of logs) expect(JSON.stringify(log.mock.calls)).not.toContain(KEY);
  });

  it('says where the key before went, and that the address is typed anew', async () => {
    const { user } = await open('apiKeyOwnAddress');
    await user.click(await button('更換金鑰'));
    expect(
      await screen.findByText('現在這把送到 gateway.example.com；要沿用，請再填一次網址'),
    ).toBeVisible();
  });
});

it('is shown from its top, where what keeps it from working stands, to whoever was led there', async () => {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.agy.play(2, 'suspended');
  const scroll = vi.spyOn(Element.prototype, 'scrollIntoView');
  const view = renderWithProviders(
    <AccountSettingsNavigation.Provider value={{ show: () => {}, field: 'antigravity' }}>
      <Group />
    </AccountSettingsNavigation.Provider>,
    { connection },
  );
  dispose = view.unmount;
  await waitFor(async () => expect(await button('打開申訴網頁')).toHaveFocus());
  expect(scroll.mock.calls).toEqual([[{ block: 'start' }]]);
});

describe('signing in with a Google account', () => {
  it('asks for nothing before the risks were read and agreed to, all by keyboard', async () => {
    const { user, call } = await open('signedOut');
    (await button(/^Google 帳號.*登入/)).focus();
    await user.keyboard('{Enter}');
    const risks = await screen.findByRole('region', { name: '用 Google 帳號登入之前' });
    await waitFor(() => expect(risks).toHaveFocus());
    const said = within(risks)
      .getAllByRole('listitem')
      .map((each) => each.textContent);
    expect(said).toHaveLength(7);
    expect(said.join()).toMatch(
      /只用官方程式.*第三方畫面.*許多人共用.*只能申訴一次.*家庭群組管理員.*整個 Google 帳號.*地區一樣/,
    );
    expect(within(risks).getByText(/^建議先用 API 金鑰/)).toBeVisible();
    expect(callsOf(call, 'provider.signIn')).toEqual([]);
    // Cancel, go on, use a key: in that order.
    await user.tab();
    await user.tab();
    expect(within(risks).getByRole('button', { name: '知道了，繼續登入' })).toHaveFocus();
    await user.keyboard('{Enter}');
    expect(callsOf(call, 'provider.signIn')).toEqual([{ ...TARGET, way: { kind: 'browser' } }]);
    expect(await screen.findByText('dev@example.com · Google AI Pro')).toBeVisible();
  });

  it('brings the risks into sight, and what unfolds instead of them', async () => {
    const shown: Element[] = [];
    const before = Element.prototype.scrollIntoView;
    Element.prototype.scrollIntoView = function scrollIntoView(this: Element) {
      shown.push(this);
    };
    try {
      const { user } = await open('signedOut');
      await user.click(await button(/^Google 帳號.*登入/));
      const risks = await screen.findByRole('region', { name: '用 Google 帳號登入之前' });
      await waitFor(() => expect(shown).toEqual([risks]));
      await user.click(await button('改用 API 金鑰'));
      const field = await screen.findByLabelText('API 金鑰');
      await waitFor(() => expect(shown).toEqual([risks, field.closest('form')]));
    } finally {
      Element.prototype.scrollIntoView = before;
    }
  });

  it('leads from the risks to a key instead', async () => {
    const { user, call } = await open('signedOut');
    await user.click(await button(/^Google 帳號.*登入/));
    await user.click(await button('改用 API 金鑰'));
    await waitFor(() => expect(screen.getByLabelText('API 金鑰')).toHaveFocus());
    expect(callsOf(call, 'provider.signIn')).toEqual([]);
  });

  it('shows the risks again to whoever has to sign in again', async () => {
    const { user, call } = await open('ended');
    expect(await screen.findByText('需要重新登入')).toBeVisible();
    await user.click(await button('重新登入…'));
    expect(await screen.findByRole('region', { name: '用 Google 帳號登入之前' })).toBeVisible();
    expect(callsOf(call, 'provider.signIn')).toEqual([]);
  });

  it('happens in the account’s Chrome only, and never offers this computer’s browser', async () => {
    const { user, call, container } = await open('browserSignIn');
    const steps = within(await screen.findByRole('list', { name: '登入進度' }));
    expect(steps.getByText('在這個帳號的 Chrome 裡登入 Google')).toBeVisible();
    expect(screen.getByText(/十分鐘沒做完會自動取消/)).toBeVisible();
    await user.click(await button('再開一次'));
    expect(callsOf(call, 'provider.openSignInPage')).toEqual([TARGET]);
    expect(container.textContent).not.toMatch(/這台電腦的(瀏覽器|Chrome)/);
  });

  it('takes the page’s code where that does not come back by itself', async () => {
    const { user, call } = await open('browserSignIn');
    await user.click(await button('沒有自動完成？改用驗證碼'));
    const field = await screen.findByLabelText('驗證碼');
    await waitFor(() => expect(field).toHaveFocus());
    await user.click(await button('送出'));
    expect(await screen.findByText('先貼上驗證碼')).toBeVisible();
    await user.type(field, ' made-up-code {Enter}');
    await user.keyboard('{Enter}');
    expect(callsOf(call, 'provider.submitCode')).toEqual([{ ...TARGET, code: 'made-up-code' }]);
    expect(await screen.findByText('dev@example.com · Google AI Pro')).toBeVisible();
  });

  it('is not called off by a second press of the key that began it', async () => {
    const { user, call } = await open('signedOut', {
      prepare: ({ scenarios }) => scenarios.agy.signInEnds('waits'),
    });
    await user.click(await button(/^Google 帳號.*登入/));
    (await button('知道了，繼續登入')).focus();
    await user.keyboard('{Enter}');
    await waitFor(() => expect(screen.getByRole('region', { name: '登入進度' })).toHaveFocus());
    await user.keyboard('{Enter}');
    expect(screen.getByRole('list', { name: '登入進度' })).toBeVisible();
    expect(callsOf(call, 'provider.cancelSignIn')).toEqual([]);
    await user.tab();
    expect(screen.getByRole('list', { name: '登入進度' }).parentElement).toContainElement(
      document.activeElement as HTMLElement,
    );
  });

  it('leaves alone the one begun after the one that was called off', async () => {
    const { user, call } = await open('signedOut', {
      prepare: ({ scenarios, client }) => {
        scenarios.agy.signInEnds('waits');
        const real = client.call.bind(client);
        const answers: (() => void)[] = [];
        client.call = (async (method: 'provider.signIn', params: never) => {
          if (method === 'provider.signIn') {
            const isFirst = answers.length === 0;
            const turn = new Promise<void>((resolve) => answers.push(resolve));
            // The first is answered only once the second was asked for.
            if (isFirst) await turn;
            else answers[0]?.();
          }
          return real(method, params);
        }) as typeof client.call;
      },
    });
    const start = async () => {
      await user.click(await button(/^Google 帳號.*登入/));
      await user.click(await button('知道了，繼續登入'));
    };
    await start();
    await user.click(await button('取消'));
    await start();
    expect(await screen.findByRole('list', { name: '登入進度' })).toBeVisible();
    await waitFor(() => expect(callsOf(call, 'provider.signIn')).toHaveLength(2));
    expect(callsOf(call, 'provider.cancelSignIn')).toEqual([]);
  });

  it('is called off, back at where it began', async () => {
    const { user, call } = await open('browserSignIn');
    await user.click(await button('取消'));
    expect(callsOf(call, 'provider.cancelSignIn')).toEqual([TARGET]);
    expect(await button('貼上金鑰')).toBeVisible();
  });

  it.each([
    ['signInExpired', '十分鐘沒有做完，已經取消。'],
    ['signInFailed', 'Google 沒有同意這次登入。'],
    ['codeWrong', '驗證碼和這次登入對不上，或已經過期。請關掉舊的登入頁，再登入一次。'],
    ['signInSlow', 'Google 太久沒有回應，沒有登入成功。請再試一次。'],
  ] as const)('says why it came to nothing (%s), and starts over', async (which, said) => {
    const { user, call } = await open(which);
    const alert = within(await screen.findByRole('alert'));
    expect(alert.getByText('沒能登入 Antigravity')).toBeVisible();
    expect(alert.getByText(said)).toBeVisible();
    await user.click(alert.getByRole('button', { name: '再登入一次' }));
    expect(callsOf(call, 'provider.signIn')).toEqual([
      { ...TARGET, way: { kind: CODE_WAYS.has(which) ? 'code' : 'browser' } },
    ]);
  });
});

describe('an account that came in a copy', () => {
  it('says that the sign-in did not come along', async () => {
    await open('leftBehind');
    expect(await screen.findByText('登入沒有跟著備份或帳號副本過來')).toBeVisible();
    expect(screen.getByRole('button', { name: '貼上金鑰' })).toBeVisible();
  });
});

describe('what keeps it from working', () => {
  it('gives Google’s own words, the one appeal, and another try', async () => {
    const { user, call } = await open('suspended');
    const notice = within(await screen.findByRole('status'));
    expect(notice.getByText('Google 停用了 Personal 的 Antigravity')).toBeVisible();
    expect(notice.getByText(/^This service has been disabled/)).toHaveAttribute('lang', 'en');
    expect(notice.getByText(/只能申訴一次/)).toBeVisible();
    await user.click(notice.getByRole('button', { name: '打開申訴網頁' }));
    expect(callsOf(call, 'browser.open')).toEqual([
      { instance: ids.personal, url: 'https://antigravity.google.com/appeal' },
    ]);
    await user.click(notice.getByRole('button', { name: '已經恢復，再試一次' }));
    expect(callsOf(call, 'provider.tryAgain')).toEqual([TARGET]);
    await waitFor(() => expect(screen.queryByText(/^Google 停用了/)).toBeNull());
  });

  it('names whose address said so where it is not Google, and offers no appeal', async () => {
    const { user } = await open('suspendedOwnAddress');
    const notice = within(await screen.findByRole('status'));
    expect(notice.getByText('gateway.example.com 說這個帳號已被停用')).toBeVisible();
    expect(notice.getByText('gateway.example.com 的原話')).toBeVisible();
    expect(screen.getAllByText('已被停用')[0]).toBeVisible();
    expect(notice.queryByText(/Google|申訴/)).toBeNull();
    expect(notice.queryByRole('button', { name: /申訴/ })).toBeNull();
    expect(notice.getByRole('button', { name: '已經恢復，再試一次' })).toBeVisible();
    await user.click(notice.getByRole('button', { name: '更換金鑰' }));
    expect(await screen.findByLabelText('API 金鑰')).toBeVisible();
  });

  it.each([
    ['keyRefused', 'Google 不接受這把金鑰'],
    ['keyRefusedOwnAddress', 'gateway.example.com 不接受這把金鑰'],
  ] as const)(
    'leads from a refused key (%s) to the field for another in one press',
    async (which, said) => {
      const { user } = await open(which);
      const notice = within(await screen.findByRole('status'));
      expect(notice.getByText(said)).toBeVisible();
      await user.click(notice.getByRole('button', { name: '更換金鑰' }));
      await waitFor(() => expect(screen.getByLabelText('API 金鑰')).toHaveFocus());
      // Pressed again it would take away what is typed.
      expect(notice.queryByRole('button', { name: '更換金鑰' })).toBeNull();
      await user.keyboard('{Escape}');
      expect(await notice.findByRole('button', { name: '更換金鑰' })).toBeVisible();
    },
  );

  it('names its own settings file that cannot be read', async () => {
    const { user, call } = await open('settingsBroken');
    const notice = within(await screen.findByRole('status'));
    expect(notice.getByText('Antigravity 的設定檔有錯，讀不出來')).toBeVisible();
    expect(notice.getByText(/antigravity-cli\/settings\.json/)).toBeVisible();
    await user.click(notice.getByRole('button', { name: '再試一次' }));
    expect(callsOf(call, 'provider.tryAgain')).toEqual([TARGET]);
  });
});

describe('what it runs on', () => {
  it('shows each group of models’ limits for a Google account', async () => {
    await open('account');
    const gemini = within(await screen.findByRole('group', { name: 'Gemini' }));
    const others = within(screen.getByRole('group', { name: '其他模型' }));
    expect(gemini.getAllByRole('meter')).toHaveLength(2);
    expect(gemini.getByText('34%')).toBeVisible();
    expect(others.getByText('82%')).toBeVisible();
  });

  it('says there is none to show with a key, and never a zero', async () => {
    await open('apiKey');
    expect(await screen.findByText('沒有額度可看')).toBeVisible();
    expect(screen.queryByRole('meter')).toBeNull();
    expect(screen.queryByText('0%')).toBeNull();
  });

  it('leaves the plan out where it could not be read', async () => {
    await open('accountNoPlan');
    expect(await screen.findByText('dev@example.com')).toBeVisible();
  });

  it('changes how many conversations are open at once, and goes back to the usual', async () => {
    const { user, call } = await open('apiKey');
    const field = await screen.findByRole('textbox', { name: '最多幾段' });
    expect(field).toHaveValue('2');
    expect(screen.queryByRole('button', { name: '改回 2 段' })).toBeNull();
    await user.clear(field);
    await user.type(field, '4{Enter}');
    await user.click(await button('改回 2 段'));
    expect(callsOf(call, 'provider.setChatLimit')).toEqual([{ ...TARGET, limit: 4 }, TARGET]);
    await waitFor(() => expect(field).toHaveValue('2'));
  });

  it('says honestly why it starts out with two', async () => {
    const { user } = await open('apiKey');
    await user.click(await button('為什麼平常是 2 段'));
    expect(await screen.findByText(/^沒有證據說開得多會被 Google 停用/)).toBeVisible();
  });

  it('shows the installation, what failed of it, and tries again', async () => {
    const { user, call, connection } = await open('installFailed');
    const alert = within(await screen.findByRole('alert'));
    expect(alert.getByText('Antigravity 沒有裝好')).toBeVisible();
    await user.click(alert.getByRole('button', { name: '再裝一次' }));
    expect(callsOf(call, 'instance.addProvider')).toEqual([TARGET]);
    expect(await screen.findByText('1.6.6')).toBeVisible();
    connection.scenarios.agy.play(2, 'installing');
    expect(await screen.findByRole('progressbar')).toHaveAttribute('aria-valuenow', '42');
    expect(screen.getByText('Claude 照常使用')).toBeVisible();
  });
});

it.each(['zh-CN', 'zh-TW', 'en', 'ja'] as const)(
  'has every word it needs in %s',
  async (language) => {
    const { connection, container } = await open('signedOut', { language });
    for (const which of ['suspended', 'keyRefused', 'account', 'ended', 'installFailed'] as const) {
      connection.scenarios.agy.play(2, which);
      await waitFor(() => expect(container.textContent).not.toMatch(/agy\.account|\{[a-z]+\}/));
    }
  },
);

describe('beside other agents', () => {
  it.each([
    ['zh-TW', 'Claude 照常使用', 'Claude 和 Codex 照常使用'],
    ['en', 'You can keep using Claude', 'You can keep using Claude and Codex'],
    ['ja', 'Claude はそのまま使えます', 'Claude と Codex はそのまま使えます'],
  ] as const)(
    'says of each that it goes on while this one is installed (%s)',
    async (language, one, both) => {
      const { unmount } = await open('installing', { language });
      expect(await screen.findByText(one)).toBeVisible();
      unmount();
      await open('installing', {
        language,
        prepare: ({ scenarios }) => scenarios.codex.play(2, 'signedIn'),
      });
      expect(await screen.findByText(both)).toBeVisible();
    },
  );
});
