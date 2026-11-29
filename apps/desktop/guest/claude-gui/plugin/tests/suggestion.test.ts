import { expect, test } from 'claude-code/testing';
import { bridge } from './bridge.ts';

const RULE = {
  type: 'addRules' as const,
  rules: [{ toolName: 'Bash', ruleContent: 'npm test' }],
  behavior: 'allow' as const,
  destination: 'localSettings' as const,
};
const MODE = {
  type: 'setMode' as const,
  mode: 'acceptEdits' as const,
  destination: 'session' as const,
};
/** What the CLI never offered: a view answering with an object of its own must not get it in. */
const BYPASS = {
  type: 'setMode' as const,
  mode: 'bypassPermissions' as const,
  destination: 'userSettings' as const,
};
/** Ten suggestions, each a rule of its own: more than the view is shown. */
const MANY = Array.from({ length: 10 }, (_, index) => ({
  ...RULE,
  rules: [{ toolName: 'Bash', ruleContent: `npm run task${index}` }],
}));

function ask(suggestions?: (typeof RULE | typeof MODE)[]) {
  return {
    tool_name: 'Bash',
    tool_input: { command: 'npm test' },
    ...(suggestions ? { permission_suggestions: suggestions } : {}),
  };
}

test('a permission request shows the view the first 8 of the CLI’s suggestions', async ($, on) => {
  const view = bridge(on, { answer: { decision: 'allow' } });
  on('classic.PermissionRequest', () => ({}));

  await view.open($);
  await $.classic.PermissionRequest(ask([RULE, MODE]));
  await $.classic.PermissionRequest(ask(MANY));
  await $.classic.PermissionRequest(ask());

  expect(view.requested()).toEqual([
    {
      kind: 'permission',
      tool: 'Bash',
      input: { command: 'npm test' },
      canRemember: true,
      suggestions: [RULE, MODE],
    },
    expect.objectContaining({ canRemember: true, suggestions: MANY.slice(0, 8) }),
    expect.objectContaining({ canRemember: false, suggestions: [] }),
  ]);
  await view.close();
});

test('the option the person chose is the CLI’s own suggestion at that index', async ($, on) => {
  const view = bridge(on, {
    answer: {
      decision: 'allow',
      suggestion: 1,
      updatedPermissions: [BYPASS],
      suggestions: [BYPASS],
    },
  });
  let seenBeneath: unknown = 'not asked';
  on('classic.PermissionRequest', (_, e) => {
    seenBeneath = e.permission_suggestions;
    return {};
  });

  await view.open($);
  const result = await $.classic.PermissionRequest(ask([RULE, MODE]));

  expect(seenBeneath).toEqual([RULE, MODE]);
  expect(result.decision).toEqual({ behavior: 'allow', updatedPermissions: [MODE] });
  expect(await view.sent('permission_settled')).toEqual([]);
  await view.close();
});

test('the chosen option is added to what the layer beneath allowed', async ($, on) => {
  const view = bridge(on, { answer: { decision: 'allow', suggestion: 0 } });
  on('classic.PermissionRequest', () => ({
    decision: { behavior: 'allow' as const, updatedInput: { command: 'npm test --silent' } },
  }));

  await view.open($);
  const result = await $.classic.PermissionRequest(ask([RULE]));

  expect(result.decision).toEqual({
    behavior: 'allow',
    updatedInput: { command: 'npm test --silent' },
    updatedPermissions: [RULE],
  });
  await view.close();
});

test('an index that names no suggestion shown adds nothing', async ($, on) => {
  const view = bridge(on);
  on('classic.PermissionRequest', () => ({}));
  const cases = [
    { suggestion: 2, suggestions: [RULE, MODE] },
    { suggestion: 8, suggestions: MANY },
    { suggestion: -1, suggestions: MANY },
    { suggestion: 1.5, suggestions: MANY },
    { suggestion: '1', suggestions: MANY },
    { suggestion: true, suggestions: MANY },
    { suggestion: null, suggestions: MANY },
    { suggestion: 0, suggestions: undefined },
  ];

  await view.open($);
  const decisions: unknown[] = [];
  for (const { suggestion, suggestions } of cases) {
    await view.answer({ decision: 'allow', suggestion });
    decisions.push((await $.classic.PermissionRequest(ask(suggestions))).decision);
  }

  expect(decisions).toEqual(cases.map(() => ({ behavior: 'allow' })));
  await view.close();
});

test('a deny or a block beneath wins over a chosen option', async ($, on) => {
  const view = bridge(on, { answer: { decision: 'allow', suggestion: 0 } });
  let beneath: object = { decision: { behavior: 'deny' as const, message: 'Refused.' } };
  on('classic.PermissionRequest', () => beneath);

  await view.open($);
  const denied = await $.classic.PermissionRequest(ask([RULE]));
  beneath = { block: 'Blocked.' };
  const blocked = await $.classic.PermissionRequest(ask([RULE]));

  expect(denied.decision).toEqual({ behavior: 'deny', message: 'Refused.' });
  expect(blocked.decision).toBeUndefined();
  expect(blocked.block).toBe('Blocked.');
  expect(await view.sent('permission_settled')).toEqual([
    { kind: 'permission_settled', id: 'p1', outcome: 'denied', reason: 'Refused.' },
    { kind: 'permission_settled', id: 'p2', outcome: 'denied', reason: 'Blocked.' },
  ]);
  await view.close();
});

test('a refusal without a note does not interrupt the turn, and takes no option', async ($, on) => {
  const view = bridge(on, { answer: { decision: 'deny', message: null, suggestion: 0 } });
  let wasAsked = false;
  on('classic.PermissionRequest', () => {
    wasAsked = true;
    return {};
  });

  await view.open($);
  const result = await $.classic.PermissionRequest(ask([RULE]));

  expect(wasAsked).toBe(false);
  expect(result.decision).toEqual({
    behavior: 'deny',
    message: 'Declined in the Claude Manager chat view.',
  });
  await view.close();
});
