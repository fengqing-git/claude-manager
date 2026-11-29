import type { On } from 'claude-code';
import { type Engine, expect, mock, test } from 'claude-code/testing';
import { bridge } from './bridge.ts';
import { HOME, type Marker, monitored, T0 } from './monitored.ts';

const PATH = `${HOME}/.local/state/claude-manager/renewal.json`;
const OPEN = { cwd: `${HOME}/shop`, surface: 'terminal' as const, isInteractive: true };
const MINUTE_MS = 60_000;
const SURFACES = ['terminal', 'desktop'] as const;
const BAND = {
  component: 'AbovePrompt' as const,
  props: {
    hasSurvey: false,
    isCollapsed: false,
    isWorking: false,
    maxRows: 12,
    bodyColumns: 80,
    scroll: { offset: 0, bodyRows: 12 },
    view: {},
  },
};
/** What the daemon writes for a seat that expires in two days, in the company's words. */
const DUE = {
  v: 1,
  email: 'seat@example.com',
  expiresAt: '2026-11-17T12:00:00Z',
  expired: false,
  daysLeft: 2,
  intervalMinutes: 45,
  title: 'Account expiring',
  body: '{email} expires on {date} ({days} days left).',
  language: 'en',
};
const DUE_BODY = /^seat@example\.com expires on (November 17, 2026|2026-11-17) \(2 days left\)\.$/;

type File = Record<string, unknown> | string | null;

/** A monitored seat's terminal session beneath the plugin, its reminder file as `given`. */
async function seat(on: On, given: File, marker: Marker = 'safe') {
  const clock = mock.clock(on);
  await clock.set(T0);
  mock.env(on, {});
  let file = given;
  let reads = 0;
  const toasts: string[] = [];
  on('fs.read', (_, e) => {
    if (e.path !== PATH) return { deny: `ENOENT: no such file or directory, open '${e.path}'` };
    reads += 1;
    if (file === null) return { deny: `ENOENT: no such file or directory, open '${PATH}'` };
    return { value: typeof file === 'string' ? file : JSON.stringify(file) };
  });
  on('ui.toast', (_, e) => {
    toasts.push(e.text);
    return { value: undefined };
  });
  on('session.start', (_, e) => ({ cwd: e.cwd }));
  monitored(on, clock, marker);
  return {
    clock,
    toasts: () => [...toasts],
    reads: () => reads,
    /** The daemon writes or removes the file. */
    become: (next: File) => {
      file = next;
    },
  };
}

/** The band's title and body as the surface draws them; null when there is none. */
async function band($: Engine, surface: (typeof SURFACES)[number]) {
  const ui = await $.ui.mount({ plugin: 'cm', surface, ...BAND });
  try {
    const [title, body] = await ui.findAll({ type: 'Text' });
    return title === undefined
      ? null
      : { title: title.text, color: title.props.color, body: body?.text ?? '' };
  } finally {
    await ui.unmount();
  }
}

test('a due seat has a band above the prompt and a toast as the session starts', async ($, on) => {
  const session = await seat(on, DUE);
  await $.session.start(OPEN);
  await session.clock.settle();

  for (const surface of SURFACES) {
    const shown = await band($, surface);
    expect(shown?.title).toBe('Account expiring');
    expect(shown?.color).toBe('warning');
    expect(shown?.body).toMatch(DUE_BODY);
  }
  const [toast, ...more] = session.toasts();
  expect(more).toEqual([]);
  expect(toast).toMatch(/^Account expiring: seat@example\.com expires on /);
});

test('the toast comes back every intervalMinutes, the band stays in between', async ($, on) => {
  const session = await seat(on, DUE);
  await $.session.start(OPEN);
  await session.clock.advance(44 * MINUTE_MS);
  expect(session.toasts()).toHaveLength(1);
  expect((await band($, 'terminal'))?.title).toBe('Account expiring');

  await session.clock.advance(MINUTE_MS);
  expect(session.toasts()).toHaveLength(2);
  await session.clock.advance(45 * MINUTE_MS);
  expect(session.toasts()).toHaveLength(3);
});

test('the band goes within a minute of the renewal, and a new reminder pops at once', async ($, on) => {
  const session = await seat(on, DUE);
  await $.session.start(OPEN);
  await session.clock.settle();
  expect(await band($, 'terminal')).not.toBeNull();

  session.become(null);
  await session.clock.advance(MINUTE_MS);
  for (const surface of SURFACES) expect(await band($, surface)).toBeNull();

  session.become({ ...DUE, title: 'Expiring again' });
  await session.clock.advance(MINUTE_MS);
  expect((await band($, 'terminal'))?.title).toBe('Expiring again');
  expect(session.toasts()).toHaveLength(2);
});

test('an expired seat changes tone, in the app’s own words and language without the company’s', async ($, on) => {
  const session = await seat(on, {
    ...DUE,
    expired: true,
    daysLeft: -1,
    title: null,
    body: null,
    language: 'zh-TW',
  });
  await $.session.start(OPEN);
  await session.clock.settle();

  const shown = await band($, 'desktop');
  expect(shown?.title).toBe('帳號已到期');
  expect(shown?.color).toBe('error');
  expect(shown?.body).toMatch(/^seat@example\.com 已於 .+ 到期。請盡快聯絡公司財務續期。$/);
  expect(session.toasts()[0]).toMatch(/^帳號已到期：seat@example\.com 已於 /);
});

test('the company’s words have their placeholders filled once, in one pass', async ($, on) => {
  const session = await seat(on, {
    ...DUE,
    title: '{email} 到期提醒 {unknown}',
    body: '剩 {days} 天，{date}‮ 前續期 {email}',
    email: '{days}@example.com',
    language: 'zh-CN',
  });
  await $.session.start(OPEN);
  await session.clock.settle();

  const shown = await band($, 'terminal');
  expect(shown?.title).toBe('{days}@example.com 到期提醒 {unknown}');
  expect(shown?.body).toMatch(/^剩 2 天，.+ 前續期 \{days\}@example\.com$/);
});

test('a session linked to the app’s chat view keeps the band and pops no toast', async ($, on) => {
  const view = bridge(on, { files: { [PATH]: JSON.stringify(DUE) } });
  await view.clock.set(T0);
  const toasts: string[] = [];
  on('ui.toast', (_, e) => {
    toasts.push(e.text);
    return { value: undefined };
  });
  monitored(on, view.clock);

  await view.open($);
  await view.clock.advance(90 * MINUTE_MS);

  expect((await band($, 'terminal'))?.title).toBe('Account expiring');
  expect(toasts).toEqual([]);
  await view.close();
});

test('a print run shows nothing and reads nothing', async ($, on) => {
  const session = await seat(on, DUE);
  await $.session.start({ ...OPEN, isInteractive: false });
  await session.clock.advance(60 * MINUTE_MS);

  expect(session.reads()).toBe(0);
  expect(session.toasts()).toEqual([]);
  expect(await band($, 'terminal')).toBeNull();
});

test('off a monitored seat the file is never read', async ($, on) => {
  const session = await seat(on, DUE, 'missing');
  await $.session.start(OPEN);
  await session.clock.advance(5 * MINUTE_MS);

  expect(session.reads()).toBe(0);
  expect(session.toasts()).toEqual([]);
  expect(await band($, 'terminal')).toBeNull();
});

test('a file that is no reminder is let go quietly', async ($, on) => {
  const session = await seat(on, 'not json');
  await $.session.start(OPEN);
  await session.clock.settle();
  expect(await band($, 'terminal')).toBeNull();

  for (const broken of [
    { ...DUE, v: 2 },
    { ...DUE, expired: 'no' },
    { ...DUE, daysLeft: 1.5 },
    [DUE],
    '',
  ]) {
    session.become(broken as File);
    await session.clock.advance(MINUTE_MS);
    expect(await band($, 'terminal')).toBeNull();
  }
  expect(session.toasts()).toEqual([]);
  expect(session.reads()).toBeGreaterThan(5);
});
