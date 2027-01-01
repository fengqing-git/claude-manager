import { afterEach, describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import type { MockAgyCase } from '@/ipc/mock/agy/cases';
import type { MockCodexCase } from '@/ipc/mock/codex/cases';
import type { MockEngineCase } from '@/ipc/mock/engines';
import type { EngineAuthorization, Provider } from '@/ipc/types';
import { ids, sampleInstance } from '@/test/fixtures';
import { providerStanding } from './providerStanding';

let connection: MockConnection | null = null;
afterEach(() => {
  connection?.dispose();
  connection = null;
});

/** How an account's agent stands once `play` put it there: in short, as the tests list it. */
async function standing(
  provider: Provider,
  play: (scenarios: MockConnection['scenarios']) => void,
  authorizations: readonly EngineAuthorization[] = [],
  account: string = ids.personal,
) {
  connection?.dispose();
  connection = createMockConnection({ live: false, latency: 0 });
  play(connection.scenarios);
  const view = await connection.client.call('instance.get', { instance: account });
  const { state, detail, way, isSettled } = providerStanding(
    i18n.getFixedT('zh-TW'),
    { view, authorizations },
    provider,
  );
  const progress = state.percent === undefined ? '' : ` ${state.percent}%`;
  const who = [detail, way].filter(Boolean).join(' · ');
  return [state.text + progress, state.tone, who, isSettled ? 'settled' : 'to see to'];
}

const CLAUDE = 'Anthropic 的程式助手';
const CODEX = 'OpenAI 的程式助手';
const ANTIGRAVITY = 'Google 的程式助手';

describe('how an account’s Claude stands', () => {
  it.each<[MockEngineCase, string, string, string, string]>([
    ['cliOnly', '已登入', 'ok', 'hello@example.net · CLI', 'settled'],
    ['both', '已登入', 'ok', 'hello@example.net · CLI', 'settled'],
    ['same', '已登入', 'ok', 'hello@example.net · CLI', 'settled'],
    ['desktopReady', '已登入', 'ok', 'studio@example.com · 桌面版', 'settled'],
    ['desktopOnly', '要授權一次', 'warn', 'studio@example.com · 桌面版', 'to see to'],
    ['cliEnded', '需要重新登入', 'warn', 'hello@example.net · CLI', 'to see to'],
    ['desktopEnded', '需要重新登入', 'warn', 'studio@example.com · 桌面版', 'to see to'],
    ['cliApi', '已登入', 'ok', '用 API 登入 · CLI', 'settled'],
    ['cliApiBefore', '已登入', 'ok', '用 API 登入 · CLI', 'settled'],
    ['cliToken', '已登入', 'ok', '用長期權杖登入 · CLI', 'settled'],
    ['cliUnsure', '已登入', 'ok', '已登入，看不出是哪一種 · CLI', 'settled'],
    ['cliTerminal', '對話還不能用', 'warn', '只在終端機裡用 API 登入 · CLI', 'to see to'],
    ['cliKeyUnasked', '已登入', 'ok', '用 API 登入 · CLI', 'settled'],
    ['cliKeyDeclined', '還沒登入', 'off', CLAUDE, 'to see to'],
    ['cliEndedKeyDeclined', '需要重新登入', 'warn', 'hello@example.net · CLI', 'to see to'],
    ['desktopApi', '對話還不能用', 'warn', '用 API 登入 · 桌面版', 'to see to'],
    ['nobody', '還沒登入', 'off', CLAUDE, 'to see to'],
  ])('is by the sign-in its conversations work with (%s)', async (which, ...expected) => {
    expect(await standing('claude', ({ engines }) => engines(2, which))).toEqual(expected);
  });

  it('says what the CLI works with where the account is set to 桌面版 and nobody is there', () => {
    const view = sampleInstance('personal');
    view.instance.engine = 'desktop';
    view.status.engines = {
      cli: { state: 'ready', signInKind: 'api' },
      desktop: { state: 'signed_out' },
      auto: 'cli',
    };
    const known = { view, authorizations: [] };
    expect(providerStanding(i18n.getFixedT('zh-TW'), known, 'claude')).toMatchObject({
      state: { text: '對話還不能用' },
      detail: '用 API 登入',
      way: 'CLI',
    });
  });

  it('is being signed in to while an authorization runs, for this account alone', async () => {
    const running = (instance: string): EngineAuthorization => ({
      id: 'one',
      instance,
      engine: 'desktop',
      state: { kind: 'checking' },
      startedAt: '2026-10-14T10:00:00Z',
    });
    const play = ({ engines }: MockConnection['scenarios']) => engines(2, 'desktopOnly');
    expect((await standing('claude', play, [running(ids.personal)]))[0]).toBe('正在登入');
    expect((await standing('claude', play, [running(ids.work)]))[0]).toBe('要授權一次');
  });
});

describe('how an account’s Codex stands', () => {
  it.each<[MockCodexCase, string, string, string, string]>([
    ['waiting', '正在準備安裝', 'off', CODEX, 'to see to'],
    ['installing', '正在安裝 42%', 'off', CODEX, 'to see to'],
    ['installingUnmeasured', '正在安裝', 'off', CODEX, 'to see to'],
    ['installFailed', '沒有裝好', 'danger', CODEX, 'to see to'],
    ['settingsBroken', '沒有啟動成功', 'danger', 'dev@example.org · ChatGPT Plus', 'to see to'],
    ['serverFailed', '沒有啟動成功', 'danger', CODEX, 'to see to'],
    ['serverFailedSignIn', '沒有啟動成功', 'danger', CODEX, 'to see to'],
    ['unread', '不確定是否登入', 'off', CODEX, 'settled'],
    ['signedOut', '還沒登入', 'off', CODEX, 'to see to'],
    ['startingSignIn', '正在登入', 'off', CODEX, 'to see to'],
    ['browserSignIn', '正在登入', 'off', CODEX, 'to see to'],
    ['codeSignIn', '正在登入', 'off', CODEX, 'to see to'],
    ['signInFailed', '還沒登入', 'off', CODEX, 'to see to'],
    ['signedIn', '已登入', 'ok', 'dev@example.org · ChatGPT Plus', 'settled'],
    ['signedInKey', '已登入', 'ok', '用 API 登入', 'settled'],
    ['ownService', '已登入', 'ok', '用 API 登入', 'settled'],
    ['ownServiceDown', '沒有啟動成功', 'danger', '用 API 登入', 'to see to'],
    ['signedInNoPlan', '已登入', 'ok', '用 ChatGPT 帳號登入', 'settled'],
    ['ended', '需要重新登入', 'warn', 'dev@example.org', 'to see to'],
    ['leftBehind', '需要重新登入', 'off', CODEX, 'to see to'],
    ['unknown', '不確定是否登入', 'off', CODEX, 'settled'],
  ])('is by its installation first, then by who is signed in (%s)', async (which, ...expected) => {
    expect(await standing('codex', ({ codex }) => codex.play(2, which))).toEqual(expected);
  });

  it('waits for the next start of an account that is stopped', async () => {
    const play = ({ codex }: MockConnection['scenarios']) => codex.play(4, 'waiting');
    expect((await standing('codex', play, [], ids.research))[0]).toBe('還沒安裝');
  });

  it('has to be signed in to again before an account from a copy was ever started', async () => {
    const play = ({ codex }: MockConnection['scenarios']) => codex.play(4, 'leftBehindWaiting');
    const [state, tone] = await standing('codex', play, [], ids.research);
    expect([state, tone]).toEqual(['需要重新登入', 'off']);
  });
});

describe('how an account’s Antigravity stands', () => {
  const PRO = 'dev@example.com · Google AI Pro';
  const KEY = '用 API 登入';

  it.each<[MockAgyCase, string, string, string, string]>([
    ['waiting', '正在準備安裝', 'off', ANTIGRAVITY, 'to see to'],
    ['installing', '正在安裝 42%', 'off', ANTIGRAVITY, 'to see to'],
    ['installingUnmeasured', '正在安裝', 'off', ANTIGRAVITY, 'to see to'],
    ['installFailed', '沒有裝好', 'danger', ANTIGRAVITY, 'to see to'],
    ['startFailed', '沒有啟動成功', 'danger', KEY, 'to see to'],
    ['unread', '不確定是否登入', 'off', ANTIGRAVITY, 'settled'],
    ['signedOut', '還沒登入', 'off', ANTIGRAVITY, 'to see to'],
    ['browserSignIn', '正在登入', 'off', ANTIGRAVITY, 'to see to'],
    ['codeSignIn', '正在登入', 'off', ANTIGRAVITY, 'to see to'],
    ['signInExpired', '還沒登入', 'off', ANTIGRAVITY, 'to see to'],
    ['apiKey', '已登入', 'ok', KEY, 'settled'],
    // The address is what may be cut short, so it comes first.
    ['apiKeyOwnAddress', '已登入', 'ok', `gateway.example.com · ${KEY}`, 'settled'],
    ['account', '已登入', 'ok', PRO, 'settled'],
    ['accountNoPlan', '已登入', 'ok', 'dev@example.com', 'settled'],
    ['accountUnnamed', '已登入', 'ok', '用 Google 帳號登入', 'settled'],
    ['ended', '需要重新登入', 'warn', 'dev@example.com', 'to see to'],
    ['leftBehind', '需要重新登入', 'off', ANTIGRAVITY, 'to see to'],
    ['suspended', '被 Google 停用', 'danger', PRO, 'to see to'],
    ['keyRefused', '金鑰不能用', 'warn', KEY, 'to see to'],
    ['settingsBroken', '設定檔有錯', 'warn', KEY, 'to see to'],
    ['unknown', '不確定是否登入', 'off', ANTIGRAVITY, 'settled'],
  ])(
    'is by its installation, then what is wrong, then who is signed in (%s)',
    async (which, ...expected) => {
      expect(await standing('antigravity', ({ agy }) => agy.play(2, which))).toEqual(expected);
    },
  );
});
