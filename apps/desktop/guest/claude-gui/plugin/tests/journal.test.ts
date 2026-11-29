import { expect, test } from 'claude-code/testing';
import { type LifecycleEvent, lifecycleLine, usageLine } from '../hooks/journal.ts';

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
    line: '{"v":1,"event":"SessionStart","session":"session-1","project":"shop","kind":null,"at":1763200000123}',
  },
  {
    event: 'UserPromptSubmit',
    session: 'session-1',
    cwd: '/home/dev',
    line: '{"v":1,"event":"UserPromptSubmit","session":"session-1","project":null,"kind":null,"at":1763200000123}',
  },
  {
    event: 'PreToolUse',
    session: 'session-1',
    cwd: '/home/dev/shop',
    tool: 'Bash',
    line: '{"v":1,"event":"PreToolUse","session":"session-1","project":"shop","kind":"running","at":1763200000123}',
  },
  {
    event: 'PostToolUse',
    session: 'session-1',
    cwd: '/home/dev/shop',
    tool: 'Bash',
    line: '{"v":1,"event":"PostToolUse","session":"session-1","project":"shop","kind":"running","at":1763200000123}',
  },
  {
    event: 'PostToolUseFailure',
    session: 'session-1',
    cwd: '/home/dev/shop',
    tool: 'Edit',
    line: '{"v":1,"event":"PostToolUseFailure","session":"session-1","project":"shop","kind":"editing","at":1763200000123}',
  },
  {
    event: 'PreToolUse',
    session: 'session-1',
    cwd: '/home/dev/shop',
    tool: 'mcp__github__issue',
    line: '{"v":1,"event":"PreToolUse","session":"session-1","project":"shop","kind":"browsing","at":1763200000123}',
  },
  {
    event: 'PreToolUse',
    session: 'session-1',
    cwd: '/home/dev/shop',
    tool: 'TodoWrite',
    line: '{"v":1,"event":"PreToolUse","session":"session-1","project":"shop","kind":"other","at":1763200000123}',
  },
  {
    event: 'PreToolUse',
    session: 'session-1',
    cwd: '/home/dev/shop',
    tool: 'constructor',
    line: '{"v":1,"event":"PreToolUse","session":"session-1","project":"shop","kind":"other","at":1763200000123}',
  },
  {
    event: 'PermissionRequest',
    session: 'session-1',
    cwd: '/home/dev/shop',
    tool: 'Bash',
    line: '{"v":1,"event":"PermissionRequest","session":"session-1","project":"shop","kind":"permission","at":1763200000123}',
  },
  {
    event: 'PermissionRequest',
    session: 'session-1',
    cwd: '/home/dev/shop',
    tool: 'AskUserQuestion',
    line: '{"v":1,"event":"PermissionRequest","session":"session-1","project":"shop","kind":"question","at":1763200000123}',
  },
  {
    event: 'PermissionRequest',
    session: 'session-1',
    cwd: '/home/dev/shop',
    tool: 'mcp__github__issue',
    line: '{"v":1,"event":"PermissionRequest","session":"session-1","project":"shop","kind":"permission","at":1763200000123}',
  },
  {
    event: 'Notification',
    session: 'session-1',
    cwd: '/home/dev/shop',
    notification: 'permission_prompt',
    line: '{"v":1,"event":"Notification","session":"session-1","project":"shop","kind":"permission","at":1763200000123}',
  },
  {
    event: 'Notification',
    session: 'session-1',
    cwd: '/home/dev/shop',
    notification: 'idle_prompt',
    line: '{"v":1,"event":"Notification","session":"session-1","project":"shop","kind":"idle","at":1763200000123}',
  },
  {
    event: 'Notification',
    session: 'session-1',
    cwd: '/home/dev/shop',
    notification: 'elicitation_url_dialog',
    line: '{"v":1,"event":"Notification","session":"session-1","project":"shop","kind":"question","at":1763200000123}',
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
    line: '{"v":1,"event":"Stop","session":"session-1","project":"shop","kind":null,"at":1763200000123}',
  },
  {
    event: 'StopFailure',
    session: 'session-1',
    cwd: '/home/dev/shop',
    line: '{"v":1,"event":"StopFailure","session":"session-1","project":"shop","kind":null,"at":1763200000123}',
  },
  {
    event: 'SessionEnd',
    session: 'session-1',
    cwd: '/',
    line: '{"v":1,"event":"SessionEnd","session":"session-1","project":null,"kind":null,"at":1763200000123}',
  },
  {
    event: 'Stop',
    session: 'session-1',
    cwd: '/home/dev/café',
    line: '{"v":1,"event":"Stop","session":"session-1","project":"caf\\u00e9","kind":null,"at":1763200000123}',
  },
  {
    event: 'Stop',
    session: 'session-1',
    cwd: '/srv/a//b/../c/./',
    line: '{"v":1,"event":"Stop","session":"session-1","project":"c","kind":null,"at":1763200000123}',
  },
  {
    event: 'Stop',
    session: 'session-1',
    cwd: '/srv/tab\tname​',
    line: '{"v":1,"event":"Stop","session":"session-1","project":"tabname","kind":null,"at":1763200000123}',
  },
  {
    event: 'Stop',
    session: 'session-1',
    cwd: '/srv/😀 x',
    line: '{"v":1,"event":"Stop","session":"session-1","project":"\\ud83d\\ude00 x","kind":null,"at":1763200000123}',
  },
  {
    event: 'Stop',
    session: 'session-1',
    cwd: `/srv/${'n'.repeat(200)}`,
    line: `{"v":1,"event":"Stop","session":"session-1","project":"${'n'.repeat(128)}","kind":null,"at":1763200000123}`,
  },
  {
    event: 'Stop',
    session: 'session-1',
    cwd: '//srv',
    line: '{"v":1,"event":"Stop","session":"session-1","project":"srv","kind":null,"at":1763200000123}',
  },
  {
    event: 'Stop',
    session: 'session-1',
    cwd: '/home/dev/../dev/',
    line: '{"v":1,"event":"Stop","session":"session-1","project":null,"kind":null,"at":1763200000123}',
  },
  {
    event: 'Stop',
    session: 'session-1',
    cwd: 'relative/path',
    line: '{"v":1,"event":"Stop","session":"session-1","project":null,"kind":null,"at":1763200000123}',
  },
  { event: 'Stop', session: 'bad id', cwd: '/home/dev/shop', line: null },
  { event: 'Stop', session: 's'.repeat(65), cwd: '/home/dev/shop', line: null },
  {
    event: 'Stop',
    session: 'a.b:c-d_e',
    cwd: '/home/dev/shop',
    line: '{"v":1,"event":"Stop","session":"a.b:c-d_e","project":"shop","kind":null,"at":1763200000123}',
  },
];

test('each lifecycle line is the one hook.py writes for the event, marked as this plugin’s', () => {
  for (const { line, event, ...fields } of HOOK_LINES) {
    const expected = line === null ? null : line.replace('{"v":1,', '{"v":1,"src":"cm",');
    expect(lifecycleLine(event, fields, HOME, AT)).toBe(expected);
  }
});

test('a usage line carries the rate limits as read, the turns it counts and the cost', () => {
  const limits = [
    { kind: 'five_hour', percentUsed: 42, resetsAt: '2026-11-15T10:00:00Z' },
    { kind: 'seven_day', percentUsed: 7.5 },
  ];

  expect(usageLine('session-1', AT, limits, 1, 0.37)).toBe(
    '{"v":1,"src":"cm","event":"Usage","session":"session-1","at":1763200000123,' +
      '"limits":[{"kind":"five_hour","percentUsed":42,"resetsAt":"2026-11-15T10:00:00Z"},' +
      '{"kind":"seven_day","percentUsed":7.5,"resetsAt":null}],"requests":1,"costUsd":0.37}',
  );
  expect(usageLine('session-1', AT, [], 0, null)).toBe(
    '{"v":1,"src":"cm","event":"Usage","session":"session-1","at":1763200000123,"limits":[],"requests":0,"costUsd":null}',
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

  const parsed = JSON.parse(usageLine('session-1', AT, [...odd, ...many], 1, -0.5) ?? 'null');

  expect(parsed.limits).toEqual([
    { kind: 'five_hour', percentUsed: 42, resetsAt: null },
    ...many.slice(0, 7).map((limit) => ({ ...limit, resetsAt: null })),
  ]);
  expect(parsed.costUsd).toBeNull();
  expect(usageLine('session-1', AT, [], 1, Number.POSITIVE_INFINITY)).toContain('"costUsd":null');
  expect(usageLine('bad id', AT, [], 1, 0)).toBeNull();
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

  const parsed = JSON.parse(usageLine('session-1', AT, limits, 1, null) ?? 'null');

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
    );
    expect(JSON.parse(line ?? 'null').limits).toEqual([
      { kind: 'five_hour', percentUsed: 1, resetsAt: isKept ? resetsAt : null },
    ]);
  }
});
