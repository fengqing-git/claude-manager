import { afterEach, describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import type { MockCodexCase } from '@/ipc/mock/codex/cases';
import type { MockEngineCase } from '@/ipc/mock/engines';
import type { ClaudeEngine, Provider } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { agentStanding } from './agentStanding';

let connection: MockConnection | null = null;
afterEach(() => {
  connection?.dispose();
  connection = null;
});

async function standing(
  provider: Provider,
  play: (scenarios: MockConnection['scenarios']) => void,
  choice?: ClaudeEngine,
) {
  connection = createMockConnection({ live: false, latency: 0 });
  play(connection.scenarios);
  const view = await connection.client.call('instance.get', { instance: ids.personal });
  return agentStanding(i18n.getFixedT('zh-TW'), view, provider, choice);
}

describe('how Claude stands in the menu of agents', () => {
  it.each<[MockEngineCase, string]>([
    ['cliOnly', 'hello@example.net'],
    ['cliApi', '用 API 登入'],
    // Whoever was signed in before is not who it works as now.
    ['cliApiBefore', '用 API 登入'],
    ['cliToken', '用長期權杖登入'],
    ['cliUnsure', '已登入，看不出是哪一種'],
  ])('is by what its conversations work with, as ready as an account (%s)', async (which, text) => {
    expect(await standing('claude', ({ engines }) => engines(2, which))).toEqual({ text });
  });

  it.each<[MockEngineCase, ClaudeEngine | undefined, string]>([
    ['cliTerminal', undefined, '只在終端機裡用 API 登入'],
    ['desktopApi', undefined, '這個帳號還沒有能用的登入'],
    ['desktopApi', 'desktop', '桌面版還沒有能用的登入'],
    ['nobody', undefined, '未登入'],
    ['cliKeyDeclined', undefined, '未登入'],
  ])('is not ready with what no conversation can use (%s, %s)', async (which, choice, text) => {
    const said = await standing('claude', ({ engines }) => engines(2, which), choice);
    expect(said).toEqual({ text, tone: 'off' });
  });
});

describe('how Codex stands there', () => {
  it.each<[MockCodexCase, string]>([
    ['signedIn', 'dev@example.org'],
    ['signedInKey', '用 API 登入'],
    ['ownService', '用 API 登入'],
  ])('is ready with a key or a service of its own as with an account (%s)', async (which, text) => {
    expect(await standing('codex', ({ codex }) => codex.play(2, which))).toEqual({ text });
  });
});
