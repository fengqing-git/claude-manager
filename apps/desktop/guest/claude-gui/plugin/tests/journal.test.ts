import type { EngineInterface } from 'claude-code';
import { expect, test } from 'claude-code/testing';
import {
  type LifecycleEvent,
  lifecycleLine,
  refusedLine,
  type SessionDesktop,
  sessionDesktop,
  switchedLine,
  usageLine,
} from '../hooks/journal.ts';

const HOME = '/home/dev';
const AT = 1_763_200_000_123.9;

interface Case {
  event: LifecycleEvent;
  session: string;
  cwd: string;
  tool?: string;
  notification?: string;
  /** What `hook.py`'s `line_for` returns for the same fields, home and time, less its newline. */
  line: string | null;
}

/** Written by crates/cm-instance/src/monitor_hooks/hook.py for these inputs. */
const HOOK_LINES: Case[] = [
  {
    event: 'SessionStart',
    session: 'session-1',
    cwd: '/home/dev/shop',
    line: '{"v":2,"event":"SessionStart","session":"session-1","project":"shop","kind":null,"at":1763200000123,"desktop":null}',
  },
  {
    event: 'UserPromptSubmit',
    session: 'session-1',
    cwd: '/home/dev',
    line: '{"v":2,"event":"UserPromptSubmit","session":"session-1","project":null,"kind":null,"at":1763200000123,"desktop":null}',
  },
  {
    event: 'PreToolUse',
    session: 'session-1',
    cwd: '/home/dev/shop',
    tool: 'Bash',
    line: '{"v":2,"event":"PreToolUse","session":"session-1","project":"shop","kind":"running","at":1763200000123,"desktop":null}',
  },
  {
    event: 'PostToolUse',
    session: 'session-1',
    cwd: '/home/dev/shop',
    tool: 'Bash',
    line: '{"v":2,"event":"PostToolUse","session":"session-1","project":"shop","kind":"running","at":1763200000123,"desktop":null}',
  },
  {
    event: 'PostToolUseFailure',
    session: 'session-1',
    cwd: '/home/dev/shop',
    tool: 'Edit',
    line: '{"v":2,"event":"PostToolUseFailure","session":"session-1","project":"shop","kind":"editing","at":1763200000123,"desktop":null}',
  },
  {
    event: 'PreToolUse',
    session: 'session-1',
    cwd: '/home/dev/shop',
    tool: 'mcp__github__issue',
    line: '{"v":2,"event":"PreToolUse","session":"session-1","project":"shop","kind":"browsing","at":1763200000123,"desktop":null}',
  },
  {
    event: 'PreToolUse',
    session: 'session-1',
    cwd: '/home/dev/shop',
    tool: 'TodoWrite',
    line: '{"v":2,"event":"PreToolUse","session":"session-1","project":"shop","kind":"other","at":1763200000123,"desktop":null}',
  },
  {
    event: 'PreToolUse',
    session: 'session-1',
    cwd: '/home/dev/shop',
    tool: 'constructor',
    line: '{"v":2,"event":"PreToolUse","session":"session-1","project":"shop","kind":"other","at":1763200000123,"desktop":null}',
  },
  {
    event: 'PermissionRequest',
    session: 'session-1',
    cwd: '/home/dev/shop',
    tool: 'Bash',
    line: '{"v":2,"event":"PermissionRequest","session":"session-1","project":"shop","kind":"permission","at":1763200000123,"desktop":null}',
  },
  {
    event: 'PermissionRequest',
    session: 'session-1',
    cwd: '/home/dev/shop',
    tool: 'AskUserQuestion',
    line: '{"v":2,"event":"PermissionRequest","session":"session-1","project":"shop","kind":"question","at":1763200000123,"desktop":null}',
  },
  {
    event: 'PermissionRequest',
    session: 'session-1',
    cwd: '/home/dev/shop',
    tool: 'mcp__github__issue',
    line: '{"v":2,"event":"PermissionRequest","session":"session-1","project":"shop","kind":"permission","at":1763200000123,"desktop":null}',
  },
  {
    event: 'Notification',
    session: 'session-1',
    cwd: '/home/dev/shop',
    notification: 'permission_prompt',
    line: '{"v":2,"event":"Notification","session":"session-1","project":"shop","kind":"permission","at":1763200000123,"desktop":null}',
  },
  {
    event: 'Notification',
    session: 'session-1',
    cwd: '/home/dev/shop',
    notification: 'idle_prompt',
    line: '{"v":2,"event":"Notification","session":"session-1","project":"shop","kind":"idle","at":1763200000123,"desktop":null}',
  },
  {
    event: 'Notification',
    session: 'session-1',
    cwd: '/home/dev/shop',
    notification: 'elicitation_url_dialog',
    line: '{"v":2,"event":"Notification","session":"session-1","project":"shop","kind":"question","at":1763200000123,"desktop":null}',
  },
  {
    event: 'Notification',
    session: 'session-1',
    cwd: '/home/dev/shop',
    notification: 'auth_success',
    line: null,
  },
  {
    event: 'Stop',
    session: 'session-1',
    cwd: '/home/dev/shop',
    line: '{"v":2,"event":"Stop","session":"session-1","project":"shop","kind":null,"at":1763200000123,"desktop":null}',
  },
  {
    event: 'StopFailure',
    session: 'session-1',
    cwd: '/home/dev/shop',
    line: '{"v":2,"event":"StopFailure","session":"session-1","project":"shop","kind":null,"at":1763200000123,"desktop":null}',
  },
  {
    event: 'SessionEnd',
    session: 'session-1',
    cwd: '/',
    line: '{"v":2,"event":"SessionEnd","session":"session-1","project":null,"kind":null,"at":1763200000123,"desktop":null}',
  },
  {
    event: 'Stop',
    session: 'session-1',
    cwd: '/home/dev/café',
    line: '{"v":2,"event":"Stop","session":"session-1","project":"caf\\u00e9","kind":null,"at":1763200000123,"desktop":null}',
  },
  {
    event: 'Stop',
    session: 'session-1',
    cwd: '/srv/a//b/../c/./',
    line: '{"v":2,"event":"Stop","session":"session-1","project":"c","kind":null,"at":1763200000123,"desktop":null}',
  },
  {
    event: 'Stop',
    session: 'session-1',
    cwd: '/srv/tab\tname​',
    line: '{"v":2,"event":"Stop","session":"session-1","project":"tabname","kind":null,"at":1763200000123,"desktop":null}',
  },
  {
    event: 'Stop',
    session: 'session-1',
    cwd: '/srv/😀 x',
    line: '{"v":2,"event":"Stop","session":"session-1","project":"\\ud83d\\ude00 x","kind":null,"at":1763200000123,"desktop":null}',
  },
  {
    event: 'Stop',
    session: 'session-1',
    cwd: `/srv/${'n'.repeat(200)}`,
    line: `{"v":2,"event":"Stop","session":"session-1","project":"${'n'.repeat(128)}","kind":null,"at":1763200000123,"desktop":null}`,
  },
  {
    event: 'Stop',
    session: 'session-1',
    cwd: '//srv',
    line: '{"v":2,"event":"Stop","session":"session-1","project":"srv","kind":null,"at":1763200000123,"desktop":null}',
  },
  {
    event: 'Stop',
    session: 'session-1',
    cwd: '/home/dev/../dev/',
    line: '{"v":2,"event":"Stop","session":"session-1","project":null,"kind":null,"at":1763200000123,"desktop":null}',
  },
  {
    event: 'Stop',
    session: 'session-1',
    cwd: 'relative/path',
    line: '{"v":2,"event":"Stop","session":"session-1","project":null,"kind":null,"at":1763200000123,"desktop":null}',
  },
  { event: 'Stop', session: 'bad id', cwd: '/home/dev/shop', line: null },
  { event: 'Stop', session: 's'.repeat(65), cwd: '/home/dev/shop', line: null },
  {
    event: 'Stop',
    session: 'a.b:c-d_e',
    cwd: '/home/dev/shop',
    line: '{"v":2,"event":"Stop","session":"a.b:c-d_e","project":"shop","kind":null,"at":1763200000123,"desktop":null}',
  },
];

test('each lifecycle line is the one hook.py writes for the event, marked as this plugin’s', () => {
  for (const { line, event, ...fields } of HOOK_LINES) {
    const expected = line === null ? null : line.replace('{"v":2,', '{"v":2,"src":"cm",');
    expect(lifecycleLine(event, fields, HOME, AT, null)).toBe(expected);
  }
});

test('a line says whose session of Claude Desktop’s it is about, when that can be told', () => {
  const fields = { session: 'session-1', cwd: '/home/dev/shop' };
  const line = (desktop: SessionDesktop) =>
    JSON.parse(lifecycleLine('Stop', fields, HOME, AT, desktop) ?? 'null');

  expect(line('seat@example.com')).toMatchObject({ v: 2, desktop: 'seat@example.com' });
  expect(line(null)).toMatchObject({ v: 2, desktop: null });
  expect(line(undefined)).toEqual({ ...line(null), v: 1, desktop: undefined });
  const usage = JSON.parse(usageLine('session-1', AT, [], 1, 0, 'seat@example.com') ?? 'null');
  expect(usage).toMatchObject({ v: 2, desktop: 'seat@example.com' });
});

test('only a session Claude Desktop started belongs to the account it names', async () => {
  const told = (entrypoint?: string, email?: string) => {
    const variables: Record<string, string | undefined> = {
      CLAUDE_CODE_ENTRYPOINT: entrypoint,
      CLAUDE_CODE_USER_EMAIL: email,
    };
    const env = { get: async (name: string) => variables[name] };
    return sessionDesktop({ env } as unknown as EngineInterface);
  };

  expect(await told('claude-desktop', 'seat@example.com')).toBe('seat@example.com');
  expect(await told('cli', 'seat@example.com')).toBeNull();
  expect(await told('claude-desktop-3p', 'seat@example.com')).toBeNull();
  expect(await told(undefined, 'seat@example.com')).toBeNull();
  for (const odd of [
    undefined,
    '',
    'nobody',
    'two words@example.com',
    `${'a'.repeat(250)}@b.com`,
  ]) {
    expect(await told('claude-desktop', odd)).toBeNull();
  }
  expect(await sessionDesktop({} as EngineInterface)).toBeUndefined();
});

test('a session in Claude Code’s second place is its account’s, never the account’s own', async () => {
  const told = (folder?: string, config?: string) => {
    const env = {
      get: async (name: string) => (name === 'CLAUDE_CONFIG_DIR' ? folder : undefined),
    };
    const fs = {
      read: async (path: string) => {
        expect(path).toBe(`${folder}/.claude.json`);
        if (config === undefined) throw new Error('ENOENT');
        return config;
      },
    };
    return sessionDesktop({ env, fs } as unknown as EngineInterface);
  };
  const named = (email: unknown) => JSON.stringify({ oauthAccount: { emailAddress: email } });
  const second = '/home/dev/.claude-desktop';

  expect(await told(second, named('desk@example.com'))).toBe('desk@example.com');
  for (const odd of [undefined, '{', '{}', named(7), named('two words@example.com')]) {
    expect(await told(second, odd)).toBe('unknown@claude-desktop.invalid');
  }
  expect(await told(undefined, named('desk@example.com'))).toBeNull();
  expect(await told('/home/dev/.claude-other', named('desk@example.com'))).toBeNull();
});

test('a usage line carries the rate limits as read, the turns it counts and the cost', () => {
  const limits = [
    { kind: 'five_hour', percentUsed: 42, resetsAt: '2026-11-15T10:00:00Z' },
    { kind: 'seven_day', percentUsed: 7.5 },
  ];

  expect(usageLine('session-1', AT, limits, 1, 0.37, null)).toBe(
    '{"v":2,"src":"cm","event":"Usage","session":"session-1","at":1763200000123,' +
      '"limits":[{"kind":"five_hour","percentUsed":42,"resetsAt":"2026-11-15T10:00:00Z"},' +
      '{"kind":"seven_day","percentUsed":7.5,"resetsAt":null}],"requests":1,"costUsd":0.37,"desktop":null}',
  );
  expect(usageLine('session-1', AT, [], 0, null, null)).toBe(
    '{"v":2,"src":"cm","event":"Usage","session":"session-1","at":1763200000123,"limits":[],"requests":0,"costUsd":null,"desktop":null}',
  );
});

test('a usage line keeps 8 well-formed limits at most, and no cost it cannot count', () => {
  const odd = [
    null,
    'five_hour',
    { kind: '', percentUsed: 1 },
    { kind: 'k'.repeat(65), percentUsed: 1 },
    { kind: 'five hour', percentUsed: 1 },
    { kind: 'five_hour', percentUsed: Number.NaN },
    { kind: 'five_hour', percentUsed: '42' },
    { kind: 'five_hour', percentUsed: 42, resetsAt: 'x'.repeat(65) },
  ];
  const many = Array.from({ length: 12 }, (_, index) => ({
    kind: `k${index}`,
    percentUsed: index,
  }));

  const parsed = JSON.parse(usageLine('session-1', AT, [...odd, ...many], 1, -0.5, null) ?? 'null');

  expect(parsed.limits).toEqual([
    { kind: 'five_hour', percentUsed: 42, resetsAt: null },
    ...many.slice(0, 7).map((limit) => ({ ...limit, resetsAt: null })),
  ]);
  expect(parsed.costUsd).toBeNull();
  expect(usageLine('session-1', AT, [], 1, Number.POSITIVE_INFINITY, null)).toContain(
    '"costUsd":null',
  );
  expect(usageLine('bad id', AT, [], 1, 0, null)).toBeNull();
});

test('a usage line keeps only the limits the daemon reads, each kind once, and drops no line for one', () => {
  const ones = Array.from({ length: 7 }, (_, index) => ({ kind: `k${index}`, percentUsed: 1 }));
  const limits = [
    { kind: 'five/hour', percentUsed: 1 },
    { kind: 'été', percentUsed: 1 },
    { kind: 'five_hour\n', percentUsed: 1 },
    { kind: 'five_hour', percentUsed: -1 },
    { kind: 'five_hour', percentUsed: 10_000.5 },
    { kind: 'five_hour', percentUsed: Number.POSITIVE_INFINITY },
    { kind: 'five_hour', percentUsed: 42 },
    { kind: 'five_hour', percentUsed: 43 },
    { kind: 'seven_day', percentUsed: 10_000 },
    { kind: 'a.b:c-d_e', percentUsed: 0 },
    ...ones,
  ];

  const parsed = JSON.parse(usageLine('session-1', AT, limits, 1, null, null) ?? 'null');

  expect(parsed.limits).toEqual([
    { kind: 'five_hour', percentUsed: 42, resetsAt: null },
    { kind: 'seven_day', percentUsed: 10_000, resetsAt: null },
    { kind: 'a.b:c-d_e', percentUsed: 0, resetsAt: null },
    ...ones.slice(0, 5).map((limit) => ({ ...limit, resetsAt: null })),
  ]);
});

test('a reset time the daemon would refuse is null, and the limit is kept', () => {
  const resets: [unknown, boolean][] = [
    ['2026-11-15T10:00:00Z', true],
    ['2026-11-15T10:00:00.5Z', true],
    ['2026-11-15T10:00:00.123456789Z', true],
    ['2026-11-15T18:00:00+08:00', true],
    ['2026-11-15T04:30:00-0530', true],
    ['2026-11-15T10:00:00.1234567890Z', false],
    ['2026-11-15T10:00:00.Z', false],
    ['2026-11-15T10:00:00', false],
    ['2026-11-15 10:00:00Z', false],
    ['2026-11-15T10:00:00z', false],
    ['2026-11-15T10:00:00+8:00', false],
    ['2026-11-15T10:00:00+08:00:00', false],
    ['soon', false],
    [1_763_200_000, false],
  ];

  for (const [resetsAt, isKept] of resets) {
    const line = usageLine(
      'session-1',
      AT,
      [{ kind: 'five_hour', percentUsed: 1, resetsAt }],
      1,
      null,
      null,
    );
    expect(JSON.parse(line ?? 'null').limits).toEqual([
      { kind: 'five_hour', percentUsed: 1, resetsAt: isKept ? resetsAt : null },
    ]);
  }
});

const SHOP = { session: 'session-1', cwd: '/home/dev/shop' };

test('a refusal line holds the session, the folder, the category and the time, and nothing else', () => {
  expect(refusedLine(SHOP, HOME, AT, null, 'cyber')).toBe(
    '{"v":2,"src":"cm","event":"Refusal","session":"session-1","project":"shop","category":"cyber","at":1763200000123,"desktop":null}',
  );
  expect(refusedLine({ session: 'session-1', cwd: HOME }, HOME, AT, undefined, null)).toBe(
    '{"v":1,"src":"cm","event":"Refusal","session":"session-1","project":null,"category":null,"at":1763200000123}',
  );
  expect(switchedLine(SHOP, HOME, AT, null)).toBe(
    '{"v":2,"src":"cm","event":"AutoModelSwitch","session":"session-1","project":"shop","at":1763200000123,"desktop":null}',
  );
  const odd = { session: 'bad id', cwd: '/home/dev/shop' };
  expect(refusedLine(odd, HOME, AT, null, 'cyber')).toBeNull();
  expect(switchedLine({ ...odd, session: undefined }, HOME, AT, null)).toBeNull();
});

test('a refusal line says whose session of Claude Desktop’s it is about, as any line does', () => {
  for (const line of [
    refusedLine(SHOP, HOME, AT, 'seat@example.com', 'cyber'),
    switchedLine(SHOP, HOME, AT, 'seat@example.com'),
  ]) {
    expect(JSON.parse(line ?? 'null')).toMatchObject({ v: 2, desktop: 'seat@example.com' });
  }
});

test('a category is kept exactly as the API gave it, only in the server’s shape, else null', () => {
  const longest = `${'c'.repeat(63)}9`;
  for (const kept of ['cyber', '0', 'a.b_c-d', 'bio_2', longest]) {
    expect(JSON.parse(refusedLine(SHOP, HOME, AT, null, kept) ?? 'null').category).toBe(kept);
  }
  const odd: unknown[] = [
    '',
    'Cyber',
    'CYBER',
    ' cyber',
    'cyber ',
    'cyber\n',
    '_cyber',
    '-cyber',
    '.cyber',
    'cy ber',
    'cyber/attack',
    'cyber:x',
    'été',
    'c'.repeat(65),
    42,
    true,
    ['cyber'],
    { category: 'cyber' },
    undefined,
  ];
  for (const category of odd) {
    expect(JSON.parse(refusedLine(SHOP, HOME, AT, null, category) ?? 'null').category).toBeNull();
  }
});
