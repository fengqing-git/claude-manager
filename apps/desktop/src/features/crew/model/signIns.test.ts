import { afterEach, describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import type { MockCodexCase } from '@/ipc/mock/codex/cases';
import type { MockEngineCase } from '@/ipc/mock/engines';
import type { ClaudeEngine, CrewWorker, InstanceState, TeamMemberRef } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { type SignInTrouble, saidInstead, signInReading, troubleBy, workerWith } from './signIns';
import { problemWords, signInHint, signInLines } from './words';

const CLAUDE: TeamMemberRef = { account: ids.personal };
const CODEX: TeamMemberRef = { codex: ids.personal };

let connection: MockConnection | null = null;
afterEach(async () => {
  connection?.dispose();
  connection = null;
  await i18n.changeLanguage('zh-TW');
});

async function reading(
  worker: TeamMemberRef,
  play: (scenarios: MockConnection['scenarios']) => void,
  engine: ClaudeEngine = 'cli',
) {
  connection = createMockConnection({ live: false, latency: 0 });
  play(connection.scenarios);
  const view = await connection.client.call('instance.get', { instance: ids.personal });
  const { trouble, isPaidByUse = false } = signInReading(view, worker, engine);
  return [trouble, isPaidByUse];
}

describe('what an account’s sign-in says to 協作', () => {
  it.each<[MockEngineCase, ClaudeEngine, SignInTrouble | undefined, boolean]>([
    ['cliApi', 'cli', 'refused_api', true],
    ['cliApiBefore', 'cli', 'refused_api', true],
    // A token is a plan's, which has limits.
    ['cliToken', 'cli', 'refused_token', false],
    ['cliUnsure', 'cli', 'refused', false],
    ['cliTerminal', 'cli', 'terminal_api', false],
    // `settings.json` is the CLI's: nothing there helps one that works with Claude Desktop.
    ['cliTerminal', 'desktop', undefined, false],
    // Signing in again is what it did before, and helps here too.
    ['cliEndedTerminal', 'cli', undefined, false],
    ['cliKeyUnasked', 'cli', 'refused_api', true],
    ['cliKeyDeclined', 'cli', 'declined_key', false],
    ['cliEndedKeyDeclined', 'cli', 'declined_key', false],
    // Agreeing to it would not help one that works with Claude Desktop.
    ['cliKeyDeclined', 'desktop', undefined, false],
    ['desktopApi', 'cli', 'desktop_api', false],
    ['desktopApi', 'desktop', 'desktop_api', false],
    ['cliOnly', 'cli', undefined, false],
    ['cliEnded', 'cli', undefined, false],
    ['desktopEnded', 'desktop', undefined, false],
    ['nobody', 'cli', undefined, false],
  ])('is by what its Claude works with: %s, %s', async (which, engine, ...expected) => {
    const said = await reading(CLAUDE, ({ engines }) => engines(2, which), engine);
    expect(said).toEqual(expected);
  });

  it.each<[MockCodexCase, SignInTrouble | undefined, boolean]>([
    ['signedInKey', 'refused_key', true],
    ['ownService', 'refused_service', true],
    ['signedIn', undefined, false],
    ['ended', undefined, false],
    ['signedOut', undefined, false],
  ])('is its Codex’s own: %s', async (which, ...expected) => {
    const play = (scenarios: MockConnection['scenarios']) => {
      scenarios.engines(2, 'cliApi');
      scenarios.codex.play(2, which);
    };
    expect(await reading(CODEX, play)).toEqual(expected);
  });

  it.each<[MockEngineCase, ClaudeEngine, InstanceState['kind'], boolean]>([
    ['cliEnded', 'cli', 'stopped', true],
    ['cliEnded', 'cli', 'failed', true],
    ['nobody', 'cli', 'stopped', true],
    ['cliEnded', 'cli', 'running', false],
    ['nobody', 'cli', 'starting', false],
    // It works, or says something else.
    ['cliOnly', 'cli', 'stopped', false],
    ['cliApi', 'cli', 'stopped', false],
    ['cliEndedKeyDeclined', 'cli', 'stopped', false],
    // `settings.json` is the CLI's.
    ['desktopEnded', 'desktop', 'stopped', false],
  ])('is read again as its Linux starts: %s, %s, %s', async (which, engine, kind, expected) => {
    connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.engines(2, which);
    const view = await connection.client.call('instance.get', { instance: ids.personal });
    const state = { kind } as InstanceState;
    const off = { ...view, status: { ...view.status, state } };
    expect(signInReading(off, CLAUDE, engine).isReadAtStart ?? false).toBe(expected);
    expect(signInReading(off, CODEX, engine).isReadAtStart).toBeUndefined();
  });

  it('is nothing for a program on this computer, or before the account is read', () => {
    expect(signInReading(undefined, CLAUDE, 'cli')).toEqual({});
    expect(signInReading(undefined, { agent: 'a1cx' }, 'cli')).toEqual({});
  });
});

describe('a worker as its sign-in has it', () => {
  const worker: CrewWorker = {
    worker: CLAUDE,
    name: 'Personal',
    kind: 'account',
    state: 'ready',
    windows: [{ window: 'weekly', usedPercent: 71, observedAt: '2026-12-01T06:30:00Z' }],
    running: [],
    isLive: true,
  };

  it('has no windows where it is paid by use: they are of an account from before', () => {
    const shown = workerWith(worker, { trouble: 'refused_api', isPaidByUse: true });
    expect(shown).not.toHaveProperty('windows');
    expect(shown).toMatchObject({ name: 'Personal', trouble: 'refused_api', isPaidByUse: true });
  });

  it('does not blame a key for the end of the sign-in before it', () => {
    const out: CrewWorker = { ...worker, state: 'unavailable', problem: 'signed_out' };
    const troubleWith = (detail: string) =>
      workerWith({ ...out, detail }, { trouble: 'refused_api', isPaidByUse: true }).trouble;
    expect(troubleWith('Login expired · Please run /login')).toBe('refused');
    expect(troubleWith('Please run /login · API Error: 401 OAuth token has expired.')).toBe(
      'either_api',
    );
    expect(troubleWith('Invalid API key · Fix external API key')).toBe('refused_api');
  });

  it('is as it was with an account', () => {
    expect(workerWith(worker, {})).toBe(worker);
  });

  it('keeps that its sign-in is read again as its account starts', () => {
    const out: CrewWorker = { ...worker, state: 'unavailable', problem: 'signed_out' };
    expect(workerWith(out, { isReadAtStart: true })).toEqual({ ...out, isReadAtStart: true });
  });
});

describe('what a program said as it was signed out', () => {
  it.each<[SignInTrouble | undefined, string | undefined, SignInTrouble | undefined]>([
    ['refused_api', undefined, 'refused_api'],
    ['refused_api', 'Login expired · Please run /login', 'refused'],
    ['refused_token', 'Login expired · Please run /login', 'refused'],
    // What a gateway's `401 invalid x-api-key` comes to as well.
    ['refused_api', 'Not logged in · Please run /login', 'either_api'],
    ['refused_token', 'Not logged in · Please run /login', 'either_token'],
    // Or what a gateway passes on of its own account's.
    ['refused_api', 'API Error: 401 OAuth token has expired.', 'either_api'],
    // Either of the two tokens may be the one that expired.
    ['refused_token', 'API Error: 401 OAuth token has expired.', 'refused_token'],
    // A service has words of its own, whichever they are.
    ['refused_service', 'unexpected status 401 Unauthorized: not logged in', 'refused_service'],
    [
      'refused_service',
      'Your access token could not be refreshed because your refresh token has expired. Please log out and sign in again.',
      'refused',
    ],
    // No key is there that could be at fault.
    ['declined_key', 'Login expired · Please run /login', 'declined_key'],
    ['terminal_api', 'Not logged in · Please run /login', 'terminal_api'],
    [undefined, 'Login expired · Please run /login', undefined],
  ])('tells the end of a sign-in from a key turned down: %s, %s', (trouble, said, expected) => {
    expect(troubleBy(trouble, said)).toBe(expected);
  });
});

describe('a sign-in that is none of an account’s', () => {
  const TROUBLES: Record<Exclude<SignInTrouble, 'declined_key'>, true> = {
    desktop_api: true,
    terminal_api: true,
    terminal_token: true,
    refused: true,
    refused_api: true,
    refused_token: true,
    refused_service: true,
    refused_key: true,
    either_api: true,
    either_token: true,
  };
  const troubles = Object.keys(TROUBLES) as (keyof typeof TROUBLES)[];

  it.each(['zh-TW', 'zh-CN', 'en', 'ja'])('is never asked for again in %s', async (language) => {
    await i18n.changeLanguage(language);
    const t = i18n.t.bind(i18n);
    const ended = [problemWords(t, 'signed_out'), problemWords(t, 'signed_out', 'Work')];
    const said = troubles.flatMap((trouble) => [
      problemWords(t, 'signed_out', undefined, trouble),
      problemWords(t, 'signed_out', 'Work', trouble),
    ]);
    for (const words of said) {
      expect(ended).not.toContain(words);
      expect(words).not.toMatch(/[{}_]|problem/);
    }
    // A key is called one wherever it is set.
    expect(new Set(said).size).toBe(new Set(troubles.map(saidInstead)).size * 2);
  });

  it.each(['zh-TW', 'zh-CN', 'en', 'ja'])(
    'is mended as a conversation of the account says, in %s',
    (language) => {
      const t = i18n.getFixedT(language);
      for (const [key, where] of [
        ['api', /~\/\.claude\/settings\.json/],
        ['token', /~\/\.claude\/settings\.json/],
        // Which of the two a service takes its key from, nobody can tell.
        ['service', /^(?=.*~\/\.codex\b)(?=.*config\.toml).*auth\.json/],
      ] as const) {
        const hint = signInHint(t, { trouble: `refused_${key}` });
        expect(hint).toMatch(where);
        expect(t(`chat.turnFailed.refused.${key}`)).toContain(hint);
      }
      expect(signInHint(t, { trouble: 'refused_key' })).toMatch(/Codex.*ChatGPT/);
      for (const trouble of ['either_api', 'either_token'] as const) {
        expect(signInHint(t, { trouble })).toMatch(/~\/\.claude\/settings\.json/);
        expect(problemWords(t, 'signed_out', 'Work', trouble)).toBe(
          problemWords(t, 'signed_out', 'Work', 'refused'),
        );
      }
      expect(signInHint(t, { isReadAtStart: true })).toMatch(/settings\.json/);
    },
  );

  it('changes nothing about what else keeps a worker from working', () => {
    const t = i18n.getFixedT('zh-TW');
    expect(problemWords(t, 'cannot_start', 'Work', 'refused')).toBe('Work 啟動不了');
    expect(problemWords(t, 'signed_out', 'Work', 'refused')).toBe('Work 的登入沒通過');
  });

  it('is a key or a token by its name where that was refused', () => {
    const t = i18n.getFixedT('zh-TW');
    const name = 'Work 的 Claude';
    expect(problemWords(t, 'signed_out', name, 'refused_api')).toBe(
      'Work 的 Claude 的金鑰沒有被接受',
    );
    expect(problemWords(t, 'signed_out', name, 'refused_token')).toBe(
      'Work 的 Claude 的長期權杖沒有被接受',
    );
    expect(problemWords(t, 'signed_out', undefined, 'refused_service')).toBe('金鑰沒有被接受');
    expect(problemWords(t, 'cannot_start', 'Work', 'refused_api')).toBe('Work 啟動不了');
  });

  it('is asked for again beside a key they declined', () => {
    const t = i18n.getFixedT('zh-TW');
    expect(problemWords(t, 'signed_out', undefined, 'declined_key')).toBe('要重新登入');
    expect(problemWords(t, 'signed_out', 'Work', 'declined_key')).toBe('Work 要重新登入');
  });

  it('comes with what helps where 協作 cannot reach it', () => {
    const t = i18n.getFixedT('zh-TW');
    expect(signInHint(t, { trouble: 'desktop_api' })).toContain('另外登入 Claude 帳號');
    expect(signInHint(t, { trouble: 'terminal_api' })).toContain('~/.claude/settings.json');
    expect(signInHint(t, { trouble: 'terminal_token' })).toBe(
      signInHint(t, { trouble: 'terminal_api' }),
    );
    expect(signInHint(t, { trouble: 'declined_key' })).toContain('/config');
    expect(signInHint(t, { trouble: 'refused' })).toBeUndefined();
    expect(signInHint(t, {})).toBeUndefined();
  });

  it('comes with the program’s own words where those say more', () => {
    const t = i18n.getFixedT('zh-TW');
    const said = 'API Error: 401 made up';
    expect(signInLines(t, { trouble: 'refused_api' }, said)).toEqual([
      signInHint(t, { trouble: 'refused_api' }),
      said,
    ]);
    expect(signInLines(t, { trouble: 'refused_api' }, undefined)).toEqual([
      signInHint(t, { trouble: 'refused_api' }),
    ]);
    expect(signInLines(t, { trouble: 'terminal_api' }, said)).toEqual([
      signInHint(t, { trouble: 'terminal_api' }),
    ]);
    expect(signInLines(t, { trouble: 'refused' }, said)).toEqual([said]);
    const either = { trouble: 'either_api' } as const;
    expect(signInLines(t, either, said)).toEqual([signInHint(t, either), said]);
    const off = { isReadAtStart: true };
    expect(signInLines(t, off, said)).toEqual([signInHint(t, off), said]);
    expect(signInLines(t, {}, said)).toEqual([said]);
    expect(signInLines(t, {}, undefined)).toEqual([]);
  });
});
