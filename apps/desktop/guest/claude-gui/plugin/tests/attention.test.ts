import type { On } from 'claude-code';
import { expect, type Plugin, test } from 'claude-code/testing';
import { ANSWERS, bridge, QUESTION } from './bridge.ts';

/** An organization's plugin, seated above, that sends the prompt events past the person's plugins. */
const ORG: Plugin = {
  name: 'org',
  tier: 'prepend',
  register(on) {
    on('classic.PreToolUse', (_$, e, next) => next.to(e, 'append'));
    on('classic.PermissionRequest', (_$, e, next) => next.to(e, 'append'));
  },
};

/** One that sends the tool's own prompt past, and lets its permission request through. */
const ORG_PROMPTS: Plugin = {
  name: 'org',
  tier: 'prepend',
  register(on) {
    on('classic.PreToolUse', (_$, e, next) => next.to(e, 'append'));
  },
};

/** One that answers a question itself and leaves what runs beneath unfinished. */
const CUT: Plugin = {
  name: 'cut',
  tier: 'prepend',
  register(on) {
    on('tool.call', { tool: 'AskUserQuestion' }, (_$, e, next) => {
      void next(e).catch(() => {});
      return { deny: 'Cut short.' };
    });
    on('classic.PreToolUse', (_$, e, next) => next.to(e, 'append'));
  },
};

/** An organization's plugin that sends every classic event past the person's plugins. */
const ORG_CLASSIC: Plugin = {
  name: 'org',
  tier: 'prepend',
  register(on) {
    on('classic.*', (_$, e, next) => next.to(e, 'append'));
  },
};

const PERMISSION = { tool_name: 'Bash', tool_input: { command: 'ls' } };
const DIALOG = {
  notification_type: 'permission_prompt',
  message: 'Claude needs your permission to use Bash',
};

/** The call stays open, as while its dialog is up in the terminal, until the clock is moved on. */
function holdCalls(on: On, view: ReturnType<typeof bridge>) {
  on('tool.call', async () => {
    await view.clock.sleep(60_000);
    return { result: {} };
  });
}

test(
  'a question sent past the plugin is said to wait in the terminal',
  { plugins: [ORG] },
  async ($, on) => {
    const view = bridge(on, { answer: { decision: 'allow', answers: ANSWERS } });
    holdCalls(on, view);
    on('classic.PreToolUse', () => ({}));

    await view.open($);
    const call = $.tool.call({ tool: 'AskUserQuestion', questions: [QUESTION] });
    await view.clock.advance(1_400);
    expect(await view.sent('attention')).toEqual([]);
    await view.clock.advance(200);

    expect(await view.sent('attention')).toEqual([
      { kind: 'attention', reason: 'question', message: 'Which database?', skipped: true },
    ]);
    expect(view.asked()).toBe(0);
    await view.clock.advance(60_000);
    await call;
    await view.close();
  },
);

test(
  'a plan sent past the plugin is said to wait in the terminal',
  { plugins: [ORG] },
  async ($, on) => {
    const view = bridge(on, { answer: { decision: 'allow' } });
    holdCalls(on, view);
    on('classic.PreToolUse', () => ({}));

    await view.open($);
    const call = $.tool.call({ tool: 'ExitPlanMode' });
    await view.clock.advance(1_600);

    expect(await view.sent('attention')).toEqual([
      { kind: 'attention', reason: 'plan', message: '', skipped: true },
    ]);
    await view.clock.advance(60_000);
    await call;
    await view.close();
  },
);

test(
  'a question sent past the plugin waits in the terminal though its permission request came',
  { plugins: [ORG_PROMPTS] },
  async ($, on) => {
    const view = bridge(on);
    holdCalls(on, view);
    on('classic.PreToolUse', () => ({}));
    on('classic.PermissionRequest', () => ({}));

    await view.open($);
    const call = $.tool.call({ tool: 'AskUserQuestion', questions: [QUESTION] });
    await view.clock.settle();
    await $.classic.PermissionRequest({
      tool_name: 'AskUserQuestion',
      tool_input: { questions: [QUESTION] },
    });
    await view.clock.advance(1_600);

    expect(await view.sent('attention')).toEqual([
      { kind: 'attention', reason: 'question', message: 'Which database?', skipped: true },
    ]);
    expect(view.asked()).toBe(0);
    await view.clock.advance(60_000);
    await call;
    await view.close();
  },
);

test(
  'a question sent past the plugin and answered at once is not reported',
  { plugins: [ORG] },
  async ($, on) => {
    const view = bridge(on);
    on('classic.PreToolUse', () => ({}));
    on('tool.call', () => ({ result: {} }));

    await view.open($);
    await $.tool.call({ tool: 'AskUserQuestion', questions: [QUESTION] });
    await view.clock.advance(5_000);

    expect(await view.sent('attention')).toEqual([]);
    await view.close();
  },
);

test('a question a plugin above cut short is not reported', { plugins: [CUT] }, async ($, on) => {
  const view = bridge(on);
  holdCalls(on, view);
  on('classic.PreToolUse', () => ({}));
  on('classic.Notification', () => ({}));

  await view.open($);
  const result = await $.tool.call({ tool: 'AskUserQuestion', questions: [QUESTION] });
  await view.clock.advance(1_600);
  await $.classic.Notification(DIALOG);

  expect(result.deny).toBe('Cut short.');
  expect(await view.sent('attention')).toEqual([
    { kind: 'attention', reason: 'permission', message: DIALOG.message, skipped: false },
  ]);
  await view.clock.advance(60_000);
  await view.close();
});

test('a question the view answered is not reported', async ($, on) => {
  const view = bridge(on, { answer: { decision: 'allow', answers: ANSWERS } });
  holdCalls(on, view);
  on('classic.PreToolUse', () => ({}));

  await view.open($);
  const call = $.tool.call({ tool: 'AskUserQuestion', questions: [QUESTION] });
  await view.clock.advance(5_000);

  expect(await view.sent('attention')).toEqual([]);
  await view.clock.advance(60_000);
  await call;
  await view.close();
});

test('a question the view is still asking is not reported', async ($, on) => {
  const view = bridge(on);
  on('classic.PreToolUse', () => ({}));
  on('classic.Notification', () => ({}));
  on('tool.call', () => ({ result: {} }));

  await view.open($);
  const call = $.tool.call({ tool: 'AskUserQuestion', questions: [QUESTION] });
  await view.clock.advance(5_000);
  await $.classic.Notification(DIALOG);

  expect(await view.sent('attention')).toEqual([]);
  await view.answer({ decision: 'deny' });
  await call;
  await view.close();
});

test('a permission dialog in the terminal is reported', async ($, on) => {
  const view = bridge(on);
  on('classic.Notification', () => ({}));

  await view.open($);
  await $.classic.Notification({ ...DIALOG, message: 'x'.repeat(400) });

  expect(await view.sent('attention')).toEqual([
    { kind: 'attention', reason: 'permission', message: 'x'.repeat(300), skipped: false },
  ]);
  await view.close();
});

test(
  'a permission dialog whose request was sent past the plugin is reported as skipped',
  { plugins: [ORG] },
  async ($, on) => {
    const view = bridge(on, { answer: { decision: 'allow' } });
    holdCalls(on, view);
    on('classic.PermissionRequest', () => ({}));
    on('classic.Notification', () => ({}));

    await view.open($);
    const call = $.tool.call({ tool: 'Bash', command: 'ls' });
    await view.clock.settle();
    await $.classic.PermissionRequest(PERMISSION);
    await $.classic.Notification(DIALOG);

    expect(await view.sent('attention')).toEqual([
      { kind: 'attention', reason: 'permission', message: DIALOG.message, skipped: true },
    ]);
    expect(view.asked()).toBe(0);
    await view.clock.advance(60_000);
    await call;
    await view.close();
  },
);

test('a permission dialog the plugin left to the terminal is not reported as skipped', async ($, on) => {
  const view = bridge(on, { answer: { decision: 'terminal' } });
  holdCalls(on, view);
  on('classic.PermissionRequest', () => ({}));
  on('classic.Notification', () => ({}));

  await view.open($);
  const call = $.tool.call({ tool: 'Bash', command: 'ls' });
  await view.clock.settle();
  await $.classic.PermissionRequest(PERMISSION);
  await $.classic.Notification(DIALOG);

  expect(await view.sent('attention')).toEqual([
    { kind: 'attention', reason: 'permission', message: DIALOG.message, skipped: false },
  ]);
  await view.clock.advance(60_000);
  await call;
  await view.close();
});

test('a permission dialog the view is answering is not reported', async ($, on) => {
  const view = bridge(on);
  on('classic.PermissionRequest', () => ({}));
  on('classic.Notification', () => ({}));

  await view.open($);
  const request = $.classic.PermissionRequest(PERMISSION);
  await view.clock.settle();
  await $.classic.Notification(DIALOG);

  expect(await view.sent('attention')).toEqual([]);
  await view.answer({ decision: 'allow' });
  expect((await request).decision?.behavior).toBe('allow');
  await view.close();
});

test(
  'a dialog of a question already said to wait is not reported twice',
  { plugins: [ORG] },
  async ($, on) => {
    const view = bridge(on);
    holdCalls(on, view);
    on('classic.PreToolUse', () => ({}));
    on('classic.Notification', () => ({}));

    await view.open($);
    const call = $.tool.call({ tool: 'AskUserQuestion', questions: [QUESTION] });
    await view.clock.advance(1_600);
    await $.classic.Notification(DIALOG);

    expect(await view.sent('attention')).toHaveLength(1);
    await view.clock.advance(60_000);
    await call;
    await view.close();
  },
);

test('an elicitation dialog is reported and an idle prompt is not', async ($, on) => {
  const view = bridge(on);
  on('classic.Notification', () => ({}));

  await view.open($);
  await $.classic.Notification({
    notification_type: 'elicitation_dialog',
    message: 'A server asks for input.',
  });
  await $.classic.Notification({
    notification_type: 'idle_prompt',
    message: 'Claude is waiting for your input',
  });

  expect(await view.sent('attention')).toEqual([
    {
      kind: 'attention',
      reason: 'elicitation',
      message: 'A server asks for input.',
      skipped: false,
    },
  ]);
  await view.close();
});

/** The engine asks about every call, and its dialog is answered with a yes after a while. */
function askAbout(on: On, view: ReturnType<typeof bridge>, answeredAfter: number) {
  on('tool.check', () => ({ decision: 'ask' }));
  on('classic.PreToolUse', () => ({}));
  on('classic.PermissionRequest', async () => {
    await view.clock.sleep(answeredAfter);
    return { decision: { behavior: 'allow' as const } };
  });
  on('tool.call', () => ({ result: {} }));
}

test(
  'a permission ask whose events were all sent past the plugin is said to wait in the terminal',
  { plugins: [ORG_CLASSIC] },
  async ($, on) => {
    const view = bridge(on, { answer: { decision: 'allow' } });
    askAbout(on, view, 60_000);

    await view.open($);
    const call = $.tool.call({ tool: 'Bash', command: 'ls' });
    await view.clock.advance(5_900);
    expect(await view.sent('attention')).toEqual([]);
    await view.clock.advance(200);

    expect(await view.sent('attention')).toEqual([
      { kind: 'attention', reason: 'permission', message: '', skipped: true },
    ]);
    expect(view.asked()).toBe(0);
    await view.clock.advance(60_000);
    expect((await call).isError).not.toBe(true);
    await view.close();
  },
);

test(
  'a permission ask settled before long is not reported',
  { plugins: [ORG_CLASSIC] },
  async ($, on) => {
    const view = bridge(on);
    askAbout(on, view, 3_000);

    await view.open($);
    const call = $.tool.call({ tool: 'Bash', command: 'ls' });
    await view.clock.advance(10_000);

    expect((await call).isError).not.toBe(true);
    expect(await view.sent('attention')).toEqual([]);
    await view.close();
  },
);

/**
 * The engine asks about every call, its decider beneath this plugin allows at once with no dialog
 * (auto mode's classifier, or a person quick in the terminal), and the call runs on a minute.
 */
function allowUnseen(on: On, view: ReturnType<typeof bridge>) {
  on('tool.check', () => ({ decision: 'ask' }));
  on('classic.PreToolUse', () => ({}));
  on('classic.PermissionRequest', () => ({ decision: { behavior: 'allow' as const } }));
  on('classic.UserPromptSubmit', () => ({}));
  on('classic.Notification', () => ({}));
  holdCalls(on, view);
}

const COPY = { tool: 'Bash', command: 'scp -r xray geo jp203:/usr/local/share/' } as const;

test(
  'a call auto mode allowed is not said to wait in the terminal while it runs',
  { plugins: [ORG] },
  async ($, on) => {
    const view = bridge(on);
    allowUnseen(on, view);

    await view.open($);
    await $.classic.UserPromptSubmit({ prompt: 'Copy the files.', permission_mode: 'auto' });
    const call = $.tool.call(COPY);
    await view.clock.advance(30_000);

    expect(await view.sent('attention')).toEqual([]);
    await view.clock.advance(60_000);
    expect((await call).isError).not.toBe(true);
    await view.close();
  },
);

test(
  "a subagent's call auto mode allowed is not said to wait in the terminal while it runs",
  { plugins: [ORG] },
  async ($, on) => {
    const view = bridge(on);
    allowUnseen(on, view);
    on('agent.spawn', () => ({ model: 'claude-opus-5-5', agentId: 'a1' }));

    await view.open($);
    await $.agent.spawn({
      tool_use_id: 'u1',
      prompt: 'Copy the files and check the target.',
      description: 'Copy the files',
      subagentType: 'general-purpose',
      provider: { plugin: 'engine', tier: 'core' },
      parentModel: 'claude-opus-5-5',
      permissionMode: 'auto',
      background: true,
      fork: false,
    });
    const call = $.tool.call({ ...COPY, agentId: 'a1' });
    await view.clock.advance(30_000);

    expect(await view.sent('attention')).toEqual([]);
    await view.clock.advance(60_000);
    await call;
    await view.close();
  },
);

test(
  "once Claude Code's own notifications reach the plugin, an ask is not guessed to wait",
  { plugins: [ORG] },
  async ($, on) => {
    const view = bridge(on);
    allowUnseen(on, view);

    await view.open($);
    await $.classic.Notification({
      notification_type: 'idle_prompt',
      message: 'Claude is waiting for your input',
    });
    const call = $.tool.call(COPY);
    await view.clock.advance(30_000);

    expect(await view.sent('attention')).toEqual([]);
    await view.clock.advance(60_000);
    await call;
    await view.close();
  },
);

test(
  'in auto mode a dialog left to the person is still told by its notification',
  { plugins: [ORG] },
  async ($, on) => {
    const view = bridge(on);
    askAbout(on, view, 60_000);
    on('classic.UserPromptSubmit', () => ({}));
    on('classic.Notification', () => ({}));

    await view.open($);
    await $.classic.UserPromptSubmit({ prompt: 'Copy the files.', permission_mode: 'auto' });
    const call = $.tool.call(COPY);
    await view.clock.advance(6_000);
    expect(await view.sent('attention')).toEqual([]);
    await $.classic.Notification({ ...DIALOG, permission_mode: 'auto' });

    expect(await view.sent('attention')).toEqual([
      { kind: 'attention', reason: 'permission', message: DIALOG.message, skipped: true },
    ]);
    await view.clock.advance(60_000);
    await call;
    await view.close();
  },
);

test('a permission ask the plugin can put to the view is not reported', async ($, on) => {
  const view = bridge(on);
  on('tool.check', () => ({ decision: 'ask' }));
  on('classic.PreToolUse', () => ({}));
  on('classic.PermissionRequest', () => ({}));
  on('tool.call', () => ({ result: {} }));

  await view.open($);
  const call = $.tool.call({ tool: 'Bash', command: 'ls' });
  await view.clock.advance(10_000);

  expect(view.asked()).toBe(1);
  expect(await view.sent('attention')).toEqual([]);
  await view.answer({ decision: 'allow' });
  expect((await call).isError).not.toBe(true);
  await view.close();
});
