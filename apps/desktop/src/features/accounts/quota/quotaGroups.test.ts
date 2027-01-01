import { describe, expect, it } from 'vitest';
import type {
  ClaudeEngines,
  CodexQuota,
  CodexQuotaWindow,
  CodexSignIn,
  InstanceQuota,
  InstanceView,
} from '@/ipc/types';
import { codexAlone, codexBeside, sampleInstance } from '@/test/fixtures';
import { quotaGroups } from './quotaGroups';

const NOW = Date.parse('2026-10-14T10:00:00Z');
const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const at = (fromNow: number) => new Date(NOW + fromNow).toISOString();

const CLAUDE_ALONE = sampleInstance('personal');
const BOTH = codexBeside(CLAUDE_ALONE);
const CODEX_ALONE = codexAlone(CLAUDE_ALONE);

const claude = (patch: Partial<InstanceQuota> = {}): InstanceQuota => ({
  fiveHour: { percent: 62, resetsAt: at(2 * HOUR) },
  weekly: { percent: 41, resetsAt: at(72 * HOUR) },
  readAt: at(-3 * MINUTE),
  ...patch,
});

const FIVE_HOURS: CodexQuotaWindow = {
  kind: 'fiveHour',
  percent: 23,
  minutes: 300,
  resetsAt: at(3 * HOUR),
};
const WEEK: CodexQuotaWindow = {
  kind: 'weekly',
  percent: 64,
  minutes: 10_080,
  resetsAt: at(100 * HOUR),
};

const codex = (windows: CodexQuotaWindow[], patch: Partial<CodexQuota> = {}): InstanceQuota =>
  claude({ codex: { windows, isReached: false, readAt: at(-4 * MINUTE), ...patch } });

/** Each group in short: whose it is, its windows and shares, and what else is used up. */
const said = (view: InstanceView, quota: InstanceQuota | undefined) =>
  quotaGroups(view, quota, NOW).map(
    ({ provider, bars, limit, isPaidByUse }) =>
      `${provider}: ${bars
        .map(({ key, percent, tone }) => `${key} ${percent ?? '-'} ${tone}`)
        .join(', ')}${limit ? ` (${limit})` : ''}${isPaidByUse ? 'by use' : ''}`,
  );

describe('what an account’s card says of its quotas', () => {
  it('has a group for each of its agents, Claude’s first', () => {
    expect(said(BOTH, codex([FIVE_HOURS, WEEK]))).toEqual([
      'claude: five_hour 62 ok, week 41 ok',
      'codex: five_hour 23 ok, week 64 ok',
    ]);
  });

  it('has one group for an account with one of them', () => {
    expect(said(CLAUDE_ALONE, claude())).toEqual(['claude: five_hour 62 ok, week 41 ok']);
    const alone = codex([WEEK]);
    expect(said(CODEX_ALONE, { ...alone, fiveHour: null, weekly: null, readAt: null })).toEqual([
      'codex: week 64 ok',
    ]);
  });

  it('has the windows the reading gives and no other', () => {
    expect(said(BOTH, codex([WEEK]))[1]).toBe('codex: week 64 ok');
    expect(said(CLAUDE_ALONE, claude({ fiveHour: null }))).toEqual(['claude: week 41 ok']);
    const month: CodexQuotaWindow = { kind: 'other', percent: 86, minutes: 43_200 };
    expect(said(CODEX_ALONE, codex([month]))).toEqual(['codex: month 86 ok']);
    const day: CodexQuotaWindow = { kind: 'other', percent: 92, minutes: 1440 };
    expect(said(CODEX_ALONE, codex([day]))).toEqual(['codex: day 92 warn']);
  });

  it('does not make up how long a window is', () => {
    const unsaid: CodexQuotaWindow = { kind: 'other', percent: 12 };
    expect(said(CODEX_ALONE, codex([unsaid]))).toEqual(['codex: other 12 ok']);
    const weekly: CodexQuotaWindow = { kind: 'weekly', percent: 12 };
    expect(said(CODEX_ALONE, codex([weekly]))).toEqual(['codex: week 12 ok']);
  });

  it('has nothing for one whose quota nobody read, or that has none', () => {
    const unread = claude({ fiveHour: null, weekly: null, readAt: null });
    expect(said(BOTH, unread)).toEqual([]);
    expect(said(BOTH, undefined)).toEqual([]);
    // It was read and says nothing of any window.
    expect(said(CODEX_ALONE, codex([]))).toEqual([]);
    expect(said(BOTH, codex([]))).toEqual(['claude: five_hour 62 ok, week 41 ok']);
  });

  it('says of either alone that it is used up', () => {
    const full = { ...FIVE_HOURS, percent: 100 };
    expect(said(BOTH, codex([full, WEEK], { isReached: true }))).toEqual([
      'claude: five_hour 62 ok, week 41 ok',
      'codex: five_hour 100 full, week 64 ok',
    ]);
    const used = claude({ fiveHour: { percent: 100, resetsAt: at(HOUR) } });
    expect(said(BOTH, { ...codex([FIVE_HOURS]), fiveHour: used.fiveHour })).toEqual([
      'claude: five_hour 100 full, week 41 ok',
      'codex: five_hour 23 ok',
    ]);
  });

  it('tells what a company allows from the account’s own quota', () => {
    const limited = codex([WEEK], { isReached: true, isWorkspaceLimit: true });
    expect(said(BOTH, limited)[1]).toBe('codex: week 64 ok (workspace)');
    const bare = codex([], { isReached: true, isWorkspaceLimit: true });
    expect(said(CODEX_ALONE, bare)).toEqual(['codex:  (workspace)']);
  });

  it('says that it is used up where no window is, and nobody says which', () => {
    expect(said(BOTH, codex([WEEK], { isReached: true }))[1]).toBe('codex: week 64 ok (unnamed)');
  });

  it('knows when each of the two was read', () => {
    const [ofClaude, ofCodex] = quotaGroups(BOTH, codex([WEEK]), NOW);
    expect(ofClaude?.readAt).toBe(NOW - 3 * MINUTE);
    expect(ofCodex?.readAt).toBe(NOW - 4 * MINUTE);
  });
});

describe('an agent that works with an API', () => {
  const API: ClaudeEngines = {
    cli: { state: 'ready', signInKind: 'api' },
    desktop: { state: 'signed_out' },
    auto: 'cli',
  };
  const DESKTOP = { state: 'ready', email: 'studio@example.com' } as const;
  const KEY: CodexSignIn = { kind: 'signedIn', isKey: true };

  const claudeWith = (
    engines: ClaudeEngines,
    { of = CLAUDE_ALONE, engine = 'auto' }: { of?: InstanceView; engine?: 'auto' | 'desktop' } = {},
  ): InstanceView => ({
    ...of,
    instance: { ...of.instance, engine },
    status: { ...of.status, engines },
  });
  const codexWith = (signIn: CodexSignIn, of: InstanceView): InstanceView => ({
    ...of,
    status: { ...of.status, codex: { setup: { kind: 'ready' }, signIn } },
  });

  it('is paid by use, whatever was read of the account before', () => {
    expect(said(claudeWith(API), claude())).toEqual(['claude: by use']);
    const [group] = quotaGroups(claudeWith(API), claude(), NOW);
    expect(group?.readAt).toBeNull();
  });

  it('says so before anything was read, or where reading fails', () => {
    expect(said(claudeWith(API), undefined)).toEqual(['claude: by use']);
    expect(said(codexWith(KEY, CODEX_ALONE), undefined)).toEqual(['codex: by use']);
  });

  it('leaves the other one’s quota as it is', () => {
    expect(said(claudeWith(API, { of: BOTH }), codex([WEEK]))).toEqual([
      'claude: by use',
      'codex: week 64 ok',
    ]);
    expect(said(codexWith(KEY, BOTH), claude())).toEqual([
      'claude: five_hour 62 ok, week 41 ok',
      'codex: by use',
    ]);
  });

  it('is either of the two, or both', () => {
    const own: CodexSignIn = { ...KEY, isOwnService: true };
    for (const signIn of [KEY, own]) {
      expect(said(claudeWith(API, { of: codexWith(signIn, BOTH) }), claude())).toEqual([
        'claude: by use',
        'codex: by use',
      ]);
    }
  });

  it('is not Claude where its conversations work with the account of 桌面版', () => {
    const both = { ...API, desktop: DESKTOP };
    expect(said(claudeWith(both, { engine: 'desktop' }), claude())).toEqual([
      'claude: five_hour 62 ok, week 41 ok',
    ]);
    // One sign-in for both is the CLI's.
    const one = { ...both, isOneSignIn: true };
    expect(said(claudeWith(one, { engine: 'desktop' }), claude())).toEqual(['claude: by use']);
  });

  it.each<[string, ClaudeEngines]>([
    ['a token, which is a plan’s', { ...API, cli: { state: 'ready', signInKind: 'token' } }],
    ['what there is no telling of', { ...API, cli: { state: 'ready', signInKind: 'unsure' } }],
    [
      'an API that only its terminals read',
      { cli: { state: 'signed_out' }, desktop: { state: 'signed_out' }, terminalSignIn: 'api' },
    ],
    [
      'an API that only Claude Desktop works with',
      { cli: { state: 'signed_out' }, desktop: { state: 'signed_out' }, desktopSignIn: 'api' },
    ],
  ])('is not one with %s', (_, engines) => {
    expect(said(claudeWith(engines), claude())).toEqual(['claude: five_hour 62 ok, week 41 ok']);
    expect(said(claudeWith(engines), undefined)).toEqual([]);
  });
});
