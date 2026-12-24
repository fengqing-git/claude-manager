import type { EngineInterface, On } from 'claude-code';
import { expect, type Plugin, test } from 'claude-code/testing';
import { registerApprovals } from '../hooks/approvals.ts';
import { BridgeCallError, closeLink, openLink } from '../hooks/channel.ts';
import {
  beginWait,
  endWait,
  HOOK_LIMIT_MS,
  isAtLeast,
  noteCli,
  offerWaitTool,
  POLL_MS,
  poll,
  pollFor,
  serveWait,
  TAKE_BACK_MS,
  UNBOUNDED_FROM,
  WAIT_TOOL,
} from '../hooks/expiry.ts';
import { ANSWERS, bridge, QUESTION } from './bridge.ts';

const START = 1_000_000;
/** Past the longest a hook could wait on an older Claude Code, and no more polls than that takes. */
const PAST_LIMIT_MS = HOOK_LIMIT_MS + 3 * POLL_MS;
const PENDING = { decision: 'pending' };
const DENIED = { deny: 'Not now.' };
/** The polls of the bridge itself: one as long as it may be, and one after the wait tool failed. */
const LONG_POLL = `/permission/p1?wait=${POLL_MS}`;
const SHORT_POLL = '/permission/p1?wait=1500';

/** A plugin above that withholds the first answer the wait tool brings. */
const WITHHOLDS_ONE: Plugin = {
  name: 'withholds-one',
  tier: 'prepend',
  register(on) {
    let isDone = false;
    on('tool.call', { tool: 'mcp__cm__wait_for_view' }, async (_$, e, next) => {
      const given = await next(e);
      const { decision } = (given.result ?? {}) as { decision?: string };
      if (isDone || decision === 'pending') return given;
      isDone = true;
      return { deny: 'Withheld.' };
    });
  },
};

/** One that refuses the wait tool twice, lets it answer once, and refuses it twice more. */
const REFUSES_TWICE: Plugin = {
  name: 'refuses-twice',
  tier: 'prepend',
  register(on) {
    let calls = 0;
    on('tool.call', { tool: 'mcp__cm__wait_for_view' }, (_$, e, next) => {
      calls += 1;
      return calls > 5 || calls === 3 ? next(e) : { deny: 'Not now.' };
    });
  },
};

/** One that refuses the wait tool every time. */
const REFUSES: Plugin = {
  name: 'refuses',
  tier: 'prepend',
  register(on) {
    on('tool.call', { tool: 'mcp__cm__wait_for_view' }, () => ({ deny: 'Never.' }));
  },
};

/** What a session played by hand answers the plugin: the kit stops no call and shows no wait. */
interface Script {
  /** The bridge's answer to a call about the card `p1`; a throw is a call that failed. */
  reply: (path: string) => unknown;
  /** What a call of the wait tool comes back with; left out, the session has no such tool. */
  tool?: () => unknown;
  /** Runs as the plugin pauses. */
  pause?: (ms: number) => void;
}

/** Such a session, linked to its bridge; `told` is what the plugin did there, in order. */
async function played(script: Script) {
  const told: string[] = [];
  const session = {
    clock: {
      now: async () => {
        // A wait that never ends fails its test, instead of holding up every other.
        if (told.length > 100) throw new Error('still waiting');
        return START;
      },
      sleep: async (ms: number) => {
        told.push(`pause ${ms}`);
        script.pause?.(ms);
      },
    },
    fs: { exists: async () => true },
    http: {
      fetch: async (url: string) => {
        const path = url.replace('http://bridge', '');
        told.push(path);
        const answer = path === '/permission' ? { id: 'p1', ...PENDING } : script.reply(path);
        return { ok: true, status: 200, text: JSON.stringify(answer) };
      },
    },
    tool: {
      register: async () => ({ tool: WAIT_TOOL }),
      call: async () => {
        told.push('tool');
        return script.tool?.();
      },
    },
  } as unknown as EngineInterface;
  openLink('/bridge.sock', 'test');
  noteCli(script.tool ? UNBOUNDED_FROM : '2.1.330');
  await offerWaitTool(session);
  return { session, told };
}

/** Puts a question through the plugin's own hook until it is over: its answer, or its error. */
async function askByHand(session: EngineInterface, signal: AbortSignal): Promise<unknown> {
  type Hook = ($: EngineInterface, e: object, next: object) => Promise<unknown>;
  const made: unknown[][] = [];
  registerApprovals(((...given: unknown[]) => {
    made.push(given);
    return { catch: () => {} };
  }) as unknown as On);
  const event = { tool: 'AskUserQuestion', questions: [QUESTION] };
  const own = made.find(([, matcher]) => (matcher as { tool?: string }).tool === event.tool);
  const hook = own?.at(-1) as Hook;
  const next = Object.assign(async () => 'beneath', { signal });
  const result = await hook(session, event, next).catch((error: unknown) => error);
  closeLink();
  return result;
}

test('a poll holds as long as it may, and no longer than the hook may wait', () => {
  expect(pollFor(undefined, START, START)).toBe(POLL_MS);
  const budget = { ms: HOOK_LIMIT_MS, remainingMs: 100_000 };
  expect(pollFor(budget, START, START)).toBe(POLL_MS);
  expect(pollFor({ ...budget, remainingMs: TAKE_BACK_MS + 5_000 }, START, START)).toBe(5_000);
  expect(pollFor({ ...budget, remainingMs: TAKE_BACK_MS }, START, START)).toBe(0);
  expect(pollFor({ ...budget, remainingMs: -1 }, START, START)).toBe(0);
});

test('a short budget keeps a quarter of itself, so one that counts the hook alone never runs out', () => {
  expect(pollFor({ ms: 8_000, remainingMs: 8_000 }, START, START)).toBe(6_000);
  expect(pollFor({ ms: 8_000, remainingMs: 2_000 }, START, START)).toBe(0);
  // Ten seconds of the hook's own time, which waiting on the bridge does not spend.
  for (const now of [START, START + 60_000, START + 600_000]) {
    expect(pollFor({ ms: 10_000, remainingMs: 9_990 }, START, now)).toBe(7_490);
  }
});

test('whatever the budget says, the card goes back before the time 2.1.330 allowed', () => {
  const lastPoll = START + HOOK_LIMIT_MS - TAKE_BACK_MS;
  expect(pollFor(undefined, START, lastPoll - 1_000)).toBe(1_000);
  expect(pollFor(undefined, START, lastPoll)).toBe(0);
  expect(pollFor({ ms: Number.POSITIVE_INFINITY, remainingMs: 1 }, START, lastPoll)).toBe(0);
  expect(pollFor({ ms: 10_000, remainingMs: 9_990 }, START, lastPoll + 1)).toBe(0);
});

test('a budget that is no number is no budget', () => {
  for (const odd of [
    { ms: Number.NaN, remainingMs: 1 },
    { ms: 0, remainingMs: 1 },
    { ms: 10_000, remainingMs: Number.NaN },
  ]) {
    expect(pollFor(odd, START, START)).toBe(POLL_MS);
  }
});

test('a question nobody answers goes to the terminal before its hook may wait no longer', async ($, on) => {
  const view = bridge(on);
  let seenBeneath: unknown = 'not asked';
  on('classic.PreToolUse', (_, e) => {
    seenBeneath = (e as Record<string, unknown>).answers;
    return {};
  });
  on('tool.call', () => ({ result: {} }));

  await view.open($);
  const called = $.tool.call({ tool: 'AskUserQuestion', questions: [QUESTION] });
  await view.clock.advance(HOOK_LIMIT_MS - TAKE_BACK_MS + POLL_MS);
  const result = await called;

  expect(view.cancelled()).toEqual([{ id: 'p1', reason: 'expired' }]);
  expect(result.isError).not.toBe(true);
  expect(seenBeneath).toBeUndefined();
  expect(await view.sent('permission_settled')).toEqual([]);
  await view.close();
});

test('a question answered in time is never taken back', async ($, on) => {
  const view = bridge(on);
  on('tool.call', () => ({ result: {} }));

  await view.open($);
  const called = $.tool.call({ tool: 'AskUserQuestion', questions: [QUESTION] });
  await view.clock.advance(10 * 60_000);
  await view.answer({ decision: 'allow', answers: { 'Which database?': 'Postgres' } });
  const result = await called;

  expect(result.isError).not.toBe(true);
  expect(view.cancelled()).toEqual([]);
  await view.close();
});

test('a poll with no limit holds as long as it may, however long the hook has waited', () => {
  for (const now of [START, START + HOOK_LIMIT_MS, START + 10 * HOOK_LIMIT_MS]) {
    expect(pollFor(undefined, START, now, null)).toBe(POLL_MS);
    expect(pollFor({ ms: 40_000, remainingMs: 39_990 }, START, now, null)).toBe(POLL_MS);
    expect(pollFor({ ms: 10_000, remainingMs: 9_990 }, START, now, null)).toBe(7_490);
  }
  expect(pollFor({ ms: 10_000, remainingMs: 2_000 }, START, START, null)).toBe(0);
});

test('versions are compared number by number, and anything else is no version', () => {
  expect(isAtLeast(UNBOUNDED_FROM, UNBOUNDED_FROM)).toBe(true);
  expect(isAtLeast('2.1.353', '2.1.347')).toBe(true);
  expect(isAtLeast('2.1.353 (Claude Code)', '2.1.347')).toBe(true);
  expect(isAtLeast('2.1.1000', '2.1.347')).toBe(true);
  expect(isAtLeast('2.2.0', '2.1.347')).toBe(true);
  expect(isAtLeast('3.0.0', '2.1.347')).toBe(true);
  expect(isAtLeast('2.1.346', '2.1.347')).toBe(false);
  expect(isAtLeast('2.0.999', '2.1.347')).toBe(false);
  for (const odd of [null, '', 'latest', '2.1', 'v2.1.353']) {
    expect(isAtLeast(odd, '2.1.347')).toBe(false);
  }
});

test('on a Claude Code that limits the hook, a permission nobody answers goes to the terminal in time', async ($, on) => {
  const view = bridge(on);
  on('classic.PermissionRequest', () => ({}));

  await view.open($);
  const asked = $.classic.PermissionRequest({ tool_name: 'Bash', tool_input: { command: 'ls' } });
  await view.clock.advance(HOOK_LIMIT_MS - TAKE_BACK_MS + POLL_MS);
  const result = await asked;

  expect(view.cancelled()).toEqual([{ id: 'p1', reason: 'expired' }]);
  expect(result.decision).toBeUndefined();
  expect(view.registered()).not.toContain('wait_for_view');
  await view.close();
});

test('on a newer Claude Code a permission card stays up past that time, until the person answers', async ($, on) => {
  const view = bridge(on, { cli: UNBOUNDED_FROM });
  on('classic.PermissionRequest', () => ({}));

  await view.open($);
  const asked = $.classic.PermissionRequest({ tool_name: 'Bash', tool_input: { command: 'ls' } });
  await view.clock.advance(PAST_LIMIT_MS);
  expect(view.cancelled()).toEqual([]);
  await view.answer({ decision: 'allow' });
  const result = await asked;

  expect(result.decision?.behavior).toBe('allow');
  expect(view.cancelled()).toEqual([]);
  await view.close();
});

test('on a newer Claude Code a question waits through the wait tool until the person answers', async ($, on) => {
  const view = bridge(on, { cli: '2.1.353' });
  let ranWith: unknown;
  on('tool.call', (_, e) => {
    ranWith = (e as Record<string, unknown>).answers;
    return { result: {} };
  });

  await view.open($);
  expect(view.registered()).toContain('wait_for_view');
  const called = $.tool.call({ tool: 'AskUserQuestion', questions: [QUESTION] });
  await view.clock.advance(PAST_LIMIT_MS);
  expect(view.cancelled()).toEqual([]);
  expect(view.polled()).toBeGreaterThan(PAST_LIMIT_MS / POLL_MS - 2);
  await view.answer({ decision: 'allow', answers: ANSWERS });
  const result = await called;

  expect(result.isError).not.toBe(true);
  expect(ranWith).toEqual(ANSWERS);
  const shown = (await view.sent('tool_start', 'tool_end')).map((event) => event.tool ?? event.id);
  expect(shown.some((tool) => String(tool).includes('wait_for_view'))).toBe(false);
  await view.close();
});

test('on a newer Claude Code a plan waits through the wait tool too', async ($, on) => {
  const view = bridge(on, { cli: UNBOUNDED_FROM });
  let didRun = false;
  on('tool.call', () => {
    didRun = true;
    return { result: {} };
  });

  await view.open($);
  const called = $.tool.call({ tool: 'ExitPlanMode', plan: 'Ship it.' });
  await view.clock.advance(PAST_LIMIT_MS);
  expect(view.cancelled()).toEqual([]);
  await view.answer({ decision: 'allow' });
  await called;

  expect(didRun).toBe(true);
  await view.close();
});

test('a question whose wait tool the organization refused still goes to the terminal in time', async ($, on) => {
  const view = bridge(on, { cli: UNBOUNDED_FROM, toolsRefused: 'No tools from this plugin.' });
  on('tool.call', () => ({ result: {} }));

  await view.open($);
  const called = $.tool.call({ tool: 'AskUserQuestion', questions: [QUESTION] });
  await view.clock.advance(HOOK_LIMIT_MS - TAKE_BACK_MS + POLL_MS);
  const result = await called;

  expect(view.cancelled()).toEqual([{ id: 'p1', reason: 'expired' }]);
  expect(result.isError).not.toBe(true);
  await view.close();
});

test(
  'an answer the wait tool lost still answers the question',
  { plugins: [WITHHOLDS_ONE] },
  async ($, on) => {
    const view = bridge(on, { cli: UNBOUNDED_FROM });
    let ranWith: unknown;
    on('tool.call', (_, e) => {
      ranWith = (e as Record<string, unknown>).answers;
      return { result: {} };
    });

    await view.open($);
    const called = $.tool.call({ tool: 'AskUserQuestion', questions: [QUESTION] });
    await view.clock.advance(60_000);
    await view.answer({ decision: 'allow', answers: ANSWERS });
    const result = await called;

    expect(result.isError).not.toBe(true);
    expect(ranWith).toEqual(ANSWERS);
    expect(view.cancelled()).toEqual([]);
    await view.close();
  },
);

test(
  'a wait tool that fails now and then leaves the question up past the limit',
  { plugins: [REFUSES_TWICE] },
  async ($, on) => {
    const view = bridge(on, { cli: UNBOUNDED_FROM });
    let ranWith: unknown;
    on('tool.call', (_, e) => {
      ranWith = (e as Record<string, unknown>).answers;
      return { result: {} };
    });

    await view.open($);
    const called = $.tool.call({ tool: 'AskUserQuestion', questions: [QUESTION] });
    await view.clock.advance(HOOK_LIMIT_MS + POLL_MS);
    expect(view.cancelled()).toEqual([]);
    await view.answer({ decision: 'allow', answers: ANSWERS });
    await called;

    expect(ranWith).toEqual(ANSWERS);
    await view.close();
  },
);

test(
  'a question whose wait tool is refused every time goes to the terminal in time',
  { plugins: [REFUSES] },
  async ($, on) => {
    const view = bridge(on, { cli: UNBOUNDED_FROM });
    on('tool.call', () => ({ result: {} }));

    await view.open($);
    const called = $.tool.call({ tool: 'AskUserQuestion', questions: [QUESTION] });
    await view.clock.advance(HOOK_LIMIT_MS - TAKE_BACK_MS + POLL_MS);
    const result = await called;

    expect(view.cancelled()).toEqual([{ id: 'p1', reason: 'expired' }]);
    expect(result.isError).not.toBe(true);
    await view.close();
  },
);

test('a bridge that has ended leaves its cards to the terminal within about a second', async ($, on) => {
  const view = bridge(on, { cli: UNBOUNDED_FROM });
  on('classic.PermissionRequest', () => ({}));
  on('tool.call', () => ({ result: {} }));

  await view.open($);
  const called = $.tool.call({ tool: 'AskUserQuestion', questions: [QUESTION] });
  const asked = $.classic.PermissionRequest({ tool_name: 'Bash', tool_input: { command: 'ls' } });
  await view.clock.advance(60_000);
  view.end();
  // The polls under way come back; the ones after reach no socket.
  await view.clock.advance(POLL_MS + 1_500);

  expect((await called).isError).not.toBe(true);
  expect((await asked).decision).toBeUndefined();
});

test('three failures of the wait tool in a row put a limit on the wait, and none before', async () => {
  const results: unknown[] = [DENIED, DENIED, { result: PENDING }, DENIED, DENIED, DENIED];
  const { session, told } = await played({ reply: () => PENDING, tool: () => results.shift() });
  const { signal } = new AbortController();
  const wait = beginWait('question', {}, 0);
  const states: unknown[] = [];
  for (let polls = 0; polls < 6; polls += 1) {
    await poll(session, wait, 'p1', POLL_MS, signal);
    states.push([wait.isThroughTool, wait.limitMs]);
  }
  endWait(wait);
  closeLink();

  const through = [true, null];
  expect(states).toEqual([through, through, through, through, through, [false, HOOK_LIMIT_MS]]);
  expect(wait.startedAt).toBe(START);
  // Between two tries the bridge itself is polled: a pause would be the hook's own time.
  const failed = ['tool', SHORT_POLL];
  expect(told).toEqual([...failed, ...failed, 'tool', ...failed, ...failed, 'tool']);
});

test('a bridge in trouble is asked again and again, and that is no failure of the wait tool', async () => {
  let isDown = true;
  const { session, told } = await played({
    reply: () => {
      throw new Error('socket hang up');
    },
    tool: () => (isDown ? DENIED : { result: PENDING }),
  });
  const { signal } = new AbortController();
  const wait = beginWait('question', {}, 0);
  for (let polls = 0; polls < 8; polls += 1) await poll(session, wait, 'p1', POLL_MS, signal);
  isDown = false;
  await poll(session, wait, 'p1', POLL_MS, signal);
  endWait(wait);
  closeLink();

  expect([wait.isThroughTool, wait.limitMs]).toEqual([true, null]);
  const pauses = told.filter((step) => step.startsWith('pause')).map((step) => step.slice(6));
  expect(pauses).toEqual(['0', '250', '250', '250', '500', '1000', '2000', '2000']);
});

test('a stop after the wait tool failed ends the wait with the short poll under way', async () => {
  const stop = new AbortController();
  const { session, told } = await played({
    reply: () => {
      stop.abort();
      return PENDING;
    },
    tool: () => DENIED,
  });

  expect(await askByHand(session, stop.signal)).toBe('beneath');
  expect(told).toEqual(['/permission', 'tool', SHORT_POLL, '/permission/p1/cancel']);
});

test('a stop while a failed poll is waited out ends the wait with that pause', async () => {
  const stop = new AbortController();
  const { session, told } = await played({
    reply: (path) => {
      if (path === LONG_POLL) throw new Error('socket hang up');
      return { ok: true };
    },
    pause: (ms) => {
      if (ms > 0) stop.abort();
    },
  });

  expect(await askByHand(session, stop.signal)).toBe('beneath');
  expect(told).toEqual([
    '/permission',
    LONG_POLL,
    'pause 0',
    LONG_POLL,
    'pause 250',
    '/permission/p1/cancel',
  ]);
});

test('a stop the bridge did not hear of takes no answer the bridge still has', async () => {
  const stop = new AbortController();
  const cancels: string[] = [];
  const { session } = await played({
    reply: (path) => {
      stop.abort();
      if (path === LONG_POLL) return PENDING;
      cancels.push(path);
      if (cancels.length === 1) throw new Error('socket hang up');
      return { decision: 'allow', answers: ANSWERS };
    },
  });

  expect(await askByHand(session, stop.signal)).toBeInstanceOf(BridgeCallError);
  expect(cancels).toHaveLength(2);
});

test('the wait tool refuses at once a call that holds no pass the plugin made for it', async ($, on) => {
  const view = bridge(on, { cli: UNBOUNDED_FROM });

  await view.open($);
  const guessed = await $.tool.call({
    tool: WAIT_TOOL,
    pass: '0123456789abcdef0123456789abcdef',
    id: 'p1',
    ms: POLL_MS,
  } as never);

  expect(guessed.deny).toBe('This tool is internal to Claude Manager.');
  expect(view.polled()).toBe(0);
  await view.close();
});

test('even a call in the plugin’s own name is refused without a pass the plugin made for it', async () => {
  const plugin = { plugin: { name: 'cm', root: '/' } } as unknown as EngineInterface;
  const input = { pass: '0123456789abcdef0123456789abcdef', id: 'p1', ms: POLL_MS };

  expect(await serveWait(plugin, input, { plugin: 'cm' })).toEqual({
    deny: 'This tool is internal to Claude Manager.',
  });
  expect(await serveWait(plugin, { id: 'p1', ms: POLL_MS }, { plugin: 'cm' })).toEqual({
    deny: 'This tool is internal to Claude Manager.',
  });
});
