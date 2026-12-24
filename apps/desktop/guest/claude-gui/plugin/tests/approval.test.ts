import { expect, test } from 'claude-code/testing';
import { ANSWERS, bridge, QUESTION } from './bridge.ts';

const DENIED = { kind: 'permission_settled', id: 'p1', outcome: 'denied', reason: 'Refused.' };

test('an answered question runs with the answers once the layer beneath let it', async ($, on) => {
  const view = bridge(on, { answer: { decision: 'allow', answers: ANSWERS } });
  let seenBeneath: unknown;
  on('classic.PreToolUse', (_, e) => {
    seenBeneath = (e as Record<string, unknown>).answers;
    return {};
  });
  let ranWith: unknown;
  on('tool.call', (_, e) => {
    ranWith = (e as Record<string, unknown>).answers;
    return { result: {} };
  });

  await view.open($);
  const result = await $.tool.call({ tool: 'AskUserQuestion', questions: [QUESTION] });

  expect(result.isError).not.toBe(true);
  expect(seenBeneath).toEqual(ANSWERS);
  expect(ranWith).toEqual(ANSWERS);
  expect(await view.sent('permission_settled')).toEqual([]);
  await view.close();
});

test('an answered question stays refused when the layer beneath denies it', async ($, on) => {
  const view = bridge(on, { answer: { decision: 'allow', answers: ANSWERS } });
  on('classic.PreToolUse', () => ({ deny: 'Refused.' }));
  let didRun = false;
  on('tool.call', () => {
    didRun = true;
    return { result: {} };
  });

  await view.open($);
  const result = await $.tool.call({ tool: 'AskUserQuestion', questions: [QUESTION] });

  expect(result.isError).toBe(true);
  expect(result.text).toContain('Refused.');
  expect(didRun).toBe(false);
  expect(await view.sent('permission_settled')).toEqual([DENIED]);
  await view.close();
});

test('an answered question the layer beneath asks about goes back to the terminal', async ($, on) => {
  const view = bridge(on, { answer: { decision: 'allow', answers: ANSWERS } });
  on('classic.PreToolUse', () => ({ ask: 'Confirm in the terminal.' }));
  on('tool.call', () => ({ result: {} }));

  await view.open($);
  await $.tool.call({ tool: 'AskUserQuestion', questions: [QUESTION] });

  expect(await view.sent('permission_settled')).toEqual([
    { kind: 'permission_settled', id: 'p1', outcome: 'ask', reason: 'Confirm in the terminal.' },
  ]);
  await view.close();
});

test('a dismissed question is refused without asking beneath', async ($, on) => {
  const view = bridge(on, { answer: { decision: 'deny' } });
  let wasAsked = false;
  on('classic.PreToolUse', () => {
    wasAsked = true;
    return {};
  });
  on('tool.call', () => ({ result: {} }));

  await view.open($);
  const result = await $.tool.call({ tool: 'AskUserQuestion', questions: [QUESTION] });

  expect(result.isError).toBe(true);
  expect(wasAsked).toBe(false);
  expect(await view.sent('permission_settled')).toEqual([]);
  await view.close();
});

test('a question the view leaves to the terminal goes on unanswered', async ($, on) => {
  const view = bridge(on, { answer: { decision: 'terminal' } });
  let seenBeneath: unknown = 'not asked';
  on('classic.PreToolUse', (_, e) => {
    seenBeneath = (e as Record<string, unknown>).answers;
    return {};
  });
  on('tool.call', () => ({ result: {} }));

  await view.open($);
  const result = await $.tool.call({ tool: 'AskUserQuestion', questions: [QUESTION] });

  expect(result.isError).not.toBe(true);
  expect(seenBeneath).toBeUndefined();
  await view.close();
});

test('an approved plan runs once the layer beneath let it', async ($, on) => {
  const view = bridge(on, { answer: { decision: 'allow' } });
  let wasAsked = false;
  on('classic.PreToolUse', () => {
    wasAsked = true;
    return {};
  });
  let didRun = false;
  on('tool.call', () => {
    didRun = true;
    return { result: {} };
  });

  await view.open($);
  const result = await $.tool.call({ tool: 'ExitPlanMode' });

  expect(result.isError).not.toBe(true);
  expect(wasAsked).toBe(true);
  expect(didRun).toBe(true);
  expect(await view.sent('permission_settled')).toEqual([]);
  await view.close();
});

test('an approved plan stays refused when the layer beneath denies it', async ($, on) => {
  const view = bridge(on, { answer: { decision: 'allow' } });
  on('classic.PreToolUse', () => ({ deny: 'Refused.' }));
  let didRun = false;
  on('tool.call', () => {
    didRun = true;
    return { result: {} };
  });

  await view.open($);
  const result = await $.tool.call({ tool: 'ExitPlanMode' });

  expect(result.isError).toBe(true);
  expect(result.text).toContain('Refused.');
  expect(didRun).toBe(false);
  expect(await view.sent('permission_settled')).toEqual([DENIED]);
  await view.close();
});

test('a plan sent back tells Claude what the person wants changed', async ($, on) => {
  const view = bridge(on, { answer: { decision: 'deny', message: 'Split step 2 in two.' } });
  let wasAsked = false;
  on('classic.PreToolUse', () => {
    wasAsked = true;
    return {};
  });
  let didRun = false;
  on('tool.call', () => {
    didRun = true;
    return { result: {} };
  });

  await view.open($);
  const result = await $.tool.call({ tool: 'ExitPlanMode' });

  expect(result.isError).toBe(true);
  expect(result.text).toContain('Split step 2 in two.');
  expect(wasAsked).toBe(false);
  expect(didRun).toBe(false);
  expect(await view.sent('permission_settled')).toEqual([]);
  await view.close();
});

test('a plan sent back without a word says the person wants to keep planning', async ($, on) => {
  const view = bridge(on, { answer: { decision: 'deny', message: '' } });
  on('tool.call', () => ({ result: {} }));

  await view.open($);
  const result = await $.tool.call({ tool: 'ExitPlanMode' });

  expect(result.isError).toBe(true);
  expect(result.text).toContain('The person wants to keep planning.');
  await view.close();
});

test('a permission allowed in the view is allowed when the layer beneath has no objection', async ($, on) => {
  const view = bridge(on, { answer: { decision: 'allow' } });
  let wasAsked = false;
  on('classic.PermissionRequest', () => {
    wasAsked = true;
    return {};
  });

  await view.open($);
  const result = await $.classic.PermissionRequest({
    tool_name: 'Bash',
    tool_input: { command: 'ls' },
  });

  expect(wasAsked).toBe(true);
  expect(result.decision?.behavior).toBe('allow');
  expect(await view.sent('permission_settled')).toEqual([]);
  await view.close();
});

test('a permission allowed for the session carries the rules Claude Code suggested', async ($, on) => {
  const view = bridge(on, { answer: { decision: 'allow_session' } });
  on('classic.PermissionRequest', () => ({}));
  const rule = {
    type: 'addRules' as const,
    rules: [{ toolName: 'Bash', ruleContent: 'ls:*' }],
    behavior: 'allow' as const,
    destination: 'session' as const,
  };

  await view.open($);
  const result = await $.classic.PermissionRequest({
    tool_name: 'Bash',
    tool_input: { command: 'ls' },
    permission_suggestions: [rule],
  });

  expect(result.decision).toEqual({ behavior: 'allow', updatedPermissions: [rule] });
  await view.close();
});

test('a permission allowed in the view stays denied when the layer beneath denies it', async ($, on) => {
  const view = bridge(on, { answer: { decision: 'allow_session' } });
  on('classic.PermissionRequest', () => ({
    decision: { behavior: 'deny' as const, message: 'Refused.' },
  }));

  await view.open($);
  const result = await $.classic.PermissionRequest({
    tool_name: 'Bash',
    tool_input: { command: 'ls' },
    permission_suggestions: [],
  });

  expect(result.decision).toEqual({ behavior: 'deny', message: 'Refused.' });
  expect(await view.sent('permission_settled')).toEqual([DENIED]);
  await view.close();
});

test('a permission allowed in the view stays blocked when the layer beneath blocks it', async ($, on) => {
  const view = bridge(on, { answer: { decision: 'allow' } });
  on('classic.PermissionRequest', () => ({ block: 'x'.repeat(400) }));

  await view.open($);
  const result = await $.classic.PermissionRequest({
    tool_name: 'Bash',
    tool_input: { command: 'ls' },
  });

  expect(result.block).toHaveLength(400);
  expect(result.decision).toBeUndefined();
  expect(await view.sent('permission_settled')).toEqual([{ ...DENIED, reason: 'x'.repeat(300) }]);
  await view.close();
});

test('a permission whose poll fails once is still answered in the view', async ($, on) => {
  const view = bridge(on);
  on('classic.PermissionRequest', () => ({}));

  await view.open($);
  view.refusePolls(1);
  const asked = $.classic.PermissionRequest({ tool_name: 'Bash', tool_input: { command: 'ls' } });
  await view.answer({ decision: 'allow' });
  const result = await asked;

  expect(result.decision?.behavior).toBe('allow');
  expect(view.cancelled()).toEqual([]);
  await view.close();
});

test('an answer no poll could bring still counts as the card is handed over', async ($, on) => {
  const view = bridge(on);
  on('classic.PermissionRequest', () => ({}));

  await view.open($);
  view.refusePolls(Number.POSITIVE_INFINITY);
  const asked = $.classic.PermissionRequest({ tool_name: 'Bash', tool_input: { command: 'ls' } });
  await view.answer({ decision: 'allow' });
  // The hook's patience with a bridge that is there and only fails: a little over four minutes.
  await view.clock.advance(5 * 60_000);
  const result = await asked;

  expect(view.cancelled()).toEqual([{ id: 'p1', reason: 'terminal' }]);
  expect(result.decision?.behavior).toBe('allow');
  await view.close();
});

test('a permission denied in the view is denied without asking beneath', async ($, on) => {
  const view = bridge(on, { answer: { decision: 'deny', message: 'Not now.' } });
  let wasAsked = false;
  on('classic.PermissionRequest', () => {
    wasAsked = true;
    return {};
  });

  await view.open($);
  const result = await $.classic.PermissionRequest({
    tool_name: 'Bash',
    tool_input: { command: 'ls' },
  });

  expect(wasAsked).toBe(false);
  expect(result.decision).toEqual({ behavior: 'deny', message: 'Not now.' });
  expect(await view.sent('permission_settled')).toEqual([]);
  await view.close();
});
