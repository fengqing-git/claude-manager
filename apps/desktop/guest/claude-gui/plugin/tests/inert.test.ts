import { expect, test } from 'claude-code/testing';
import { QUESTION } from './bridge.ts';

/** Every `$` call the module makes anywhere, but the one read of its own variable. */
const CALLS = [
  'clock.after',
  'clock.every',
  'clock.now',
  'clock.sleep',
  'command.list',
  'command.run',
  'config.list',
  'env.set',
  'fs.exists',
  'fs.read',
  'fs.stat',
  'http.fetch',
  'mcp.connect',
  'process.run',
  'prompt.fill',
  'prompt.read',
  'prompt.submit',
  'session.append',
  'session.cwd',
  'session.id',
  'session.messages',
  'session.model',
  'session.usage',
  'session.version',
  'settings.read',
  'tool.call',
  'tool.list',
  'tool.register',
  'turn.abort',
  'ui.invalidate',
  'ui.log',
  'ui.resolve',
  'ui.toast',
];

/** `on` for an event named at run time, whose hook reads only who raised it. */
type Watch = (
  name: string,
  hook: ($: unknown, e: unknown, next: { origin: { plugin: string } }) => unknown,
) => void;

const PLAN_TOOL = 'mcp__cm__update_plan';
const ENGINE = [{ id: 'engine', text: 'engine prompt', scope: 'shared' as const }];
const NOTIFICATION =
  '<task-notification><task-id>t1</task-id><status>completed</status></task-notification>';
const STEP = {
  turnId: 't1',
  index: 0,
  model: 'claude-opus-5-5',
  effort: 'high' as const,
  messageCount: 1,
};
const TEXT = { kind: 'text' as const, index: 0, text: 'Done.' };
const RESPONSE = {
  turnId: 't1',
  index: 0,
  answer: 'Done.',
  toolUses: [],
  stopReason: 'end_turn' as const,
  usage: null,
};
const PROMPT = { text: 'Hello.', wait: false, origin: { kind: 'composer' as const } };
const COMMAND = { command: 'effort', args: 'high', origin: { kind: 'composer' as const } };
const PRESENTATION = { isFullscreen: false, columns: 80 };
/** The commands whose runs the plugin follows for the view's model menu, typed in the terminal. */
const MODE_COMMANDS = [
  { command: 'fast', args: 'on', origin: { kind: 'composer' as const } },
  { command: 'output-style', args: 'Concise', origin: { kind: 'composer' as const } },
  { command: 'config', args: '', origin: { kind: 'composer' as const } },
];
const STOP = { tool: 'TaskStop' as const, task_id: 'bash_7' };
const STYLED = { name: 'Concise', isKeepingCodingInstructions: false };
const MOVE = { old_cwd: '/', new_cwd: '/.claude/worktrees/fix-login' };
const OUTPUT = { stdout: 'a.txt\n', stderr: '', interrupted: false };
const SUGGESTED = {
  tool_name: 'Bash',
  tool_input: { command: 'ls' },
  permission_suggestions: [
    {
      type: 'addRules' as const,
      rules: [{ toolName: 'Bash', ruleContent: 'ls' }],
      behavior: 'allow' as const,
      destination: 'session' as const,
    },
  ],
};
const ENDING = {
  answer: 'Done.',
  durationMs: 5,
  isAborted: false,
  turnId: 't1',
  reason: 'error' as const,
};
const ANSWERED = {
  answer: 'Done.',
  durationMs: 72_000,
  isAborted: false,
  turnId: 't2',
  reason: 'answer' as const,
  usage: {
    input_tokens: 1200,
    output_tokens: 8400,
    cache_read_input_tokens: 51_000,
    cache_creation_input_tokens: 3100,
    model: 'claude-opus-5-5',
  },
};

test('without a rendezvous or the marker every hook passes its event on and the plugin only looks for the marker', async ($, on) => {
  const made: string[] = [];
  const reads: string[] = [];
  const reached: Record<string, unknown[]> = {};
  const reach = (event: string, e: unknown) => {
    reached[event] = [...(reached[event] ?? []), e];
  };
  let scanned: readonly string[] = [];
  let verdictBeneath: 'allow' | 'ask' = 'allow';
  on('plugin.register', (_, e) => {
    if (e.name === 'cm') scanned = e.uses.calls;
    return { allow: true };
  });
  // A tool call reaches the test's own hook below, which stands for the tool. The engine reads
  // the element tables for the band (`ui.resolve`) as it loads the plugin, not as it runs.
  for (const name of CALLS.filter((call) => call !== 'tool.call' && call !== 'ui.resolve')) {
    (on as unknown as Watch)(name, (_, e, next) => {
      if (next.origin.plugin === 'cm') made.push(name);
      else reach(name, e);
      return name === 'prompt.submit' || name === 'command.run'
        ? { text: 'ok' }
        : { deny: 'The plugin has no chat view to serve.' };
    });
  }
  on('env.get', (_, e) => {
    reads.push(e.name);
    return { value: undefined };
  });
  on('session.start', (_, e) => ({ cwd: e.cwd }));
  on('turn.start', (_, e) => {
    reach('turn.start', e);
    return { turnId: e.turnId };
  });
  on('turn.step', async function* (_, e) {
    reach('turn.step', e);
    yield TEXT;
    return RESPONSE;
  });
  on('turn.complete', (_, e) => {
    reach('turn.complete', e);
    return { text: e.answer };
  });
  on('tool.call', (_, e, next) => {
    if (next.origin.plugin === 'cm') made.push('tool.call');
    else reach('tool.call', e);
    return { result: OUTPUT, text: 'a.txt' };
  });
  on('tool.check', { tool: PLAN_TOOL }, () => ({ decision: verdictBeneath }));
  on('classic.PreToolUse', () => ({}));
  on('classic.PermissionRequest', (_, e) => {
    reach('classic.PermissionRequest', e);
    return {};
  });
  on('classic.Notification', () => ({}));
  on('classic.Stop', () => ({}));
  on('classic.CwdChanged', (_, e) => {
    reach('classic.CwdChanged', e);
    return {};
  });
  for (const name of ['classic.SessionStart', 'classic.UserPromptSubmit', 'classic.SessionEnd']) {
    (on as unknown as Watch)(name, (_, e) => {
      reach(name, e);
      return {};
    });
  }
  on('prompt.compose', () => ({ sections: ENGINE }));
  on('prompt.suggest', (_, e) => {
    reach('prompt.suggest', e);
    return { isShown: true };
  });
  on('agent.spawn', () => ({ model: 'claude-opus-5-5', agentId: 'a1' }));

  await $.session.start({ cwd: '/', surface: 'terminal', isInteractive: true });
  await $.classic.SessionStart({ source: 'startup' });
  await $.classic.UserPromptSubmit({ prompt: 'Hello.' });
  await $.prompt.submit(PROMPT);
  await $.prompt.submit({
    text: NOTIFICATION,
    wait: false,
    isMeta: true,
    origin: { kind: 'task-notification' },
  });
  await $.turn.start({ text: 'Hello.', turnId: 't1' });
  const pieces: unknown[] = [];
  const stream = $.turn.step(STEP);
  let piece = await stream.next();
  while (!piece.done) {
    pieces.push(piece.value);
    piece = await stream.next();
  }
  const ran = await $.tool.call({ tool: 'Bash', command: 'ls' });
  await $.tool.call({ tool: 'AskUserQuestion', questions: [QUESTION] });
  await $.tool.call({ tool: PLAN_TOOL, items: [] });
  await $.tool.call({ tool: 'Bash', command: 'ls', agentId: 'a1' });
  await $.tool.call({ tool: 'EnterWorktree', name: 'fix-login' });
  await $.tool.call(STOP);
  verdictBeneath = 'ask';
  const verdict = await $.tool.check({ tool: PLAN_TOOL, input: { items: [] } });
  const { sections } = await $.prompt.compose({
    model: 'claude-opus-5-5',
    promptModel: 'claude-opus-5-5',
    surfaces: [],
    tools: ['Bash', PLAN_TOOL],
    outputStyle: null,
    traits: [],
  });
  const styled = await $.prompt.compose({
    model: 'claude-opus-5-5',
    promptModel: 'claude-opus-5-5',
    surfaces: [],
    tools: ['Bash'],
    outputStyle: STYLED,
    traits: [],
  });
  const permission = await $.classic.PermissionRequest(SUGGESTED);
  await $.classic.Notification({ notification_type: 'permission_prompt', message: 'A dialog.' });
  await $.classic.Stop({ stop_hook_active: false, background_tasks: [] });
  await $.classic.CwdChanged(MOVE);
  const output = await $.command.run({ ...COMMAND, presentation: PRESENTATION });
  const modeOutputs: (string | undefined)[] = [];
  for (const typed of MODE_COMMANDS) {
    modeOutputs.push((await $.command.run({ ...typed, presentation: PRESENTATION })).text);
  }
  await $.agent.spawn({
    tool_use_id: 'u1',
    prompt: 'Look around.',
    description: 'Look around',
    subagentType: 'Explore',
    provider: { plugin: 'engine', tier: 'core' },
    parentModel: 'claude-opus-5-5',
    background: false,
    fork: false,
  });
  const ended = await $.turn.complete(ENDING);
  const suggested = await $.prompt.suggest({ text: 'Run the tests.' });
  await $.turn.start({ text: 'Go on.', turnId: 't2' });
  const answered = await $.turn.complete(ANSWERED);
  await $.classic.SessionEnd({ reason: 'prompt_input_exit' });

  // The marker is looked for as the session starts, then once a minute (here refused); the
  // limit of a plugin's conversation is read as it starts, and there is none.
  expect(made).toEqual(['fs.stat', 'clock.every']);
  expect(reads).toEqual(['CM_TOOLS', 'CM_RENDEZVOUS']);
  expect(scanned.filter((name) => name !== 'env.get')).toEqual(CALLS);
  expect(reached['prompt.submit']?.[0]).toMatchObject(PROMPT);
  expect(reached['turn.start']).toEqual([
    { text: 'Hello.', turnId: 't1' },
    { text: 'Go on.', turnId: 't2' },
  ]);
  expect(reached['turn.step']).toEqual([STEP]);
  expect(pieces).toEqual([TEXT]);
  expect(piece.value).toEqual(RESPONSE);
  expect(ran.isError).not.toBe(true);
  expect(ran.result).toEqual(OUTPUT);
  expect(reached['tool.call']).toHaveLength(6);
  expect(reached['tool.call']?.[5]).toMatchObject(STOP);
  expect(verdict.decision).toBe('ask');
  expect(sections.map((section) => section.id)).toEqual(['engine']);
  expect(styled.sections).toEqual(ENGINE);
  expect(permission.decision).toBeUndefined();
  expect(reached['classic.PermissionRequest']?.[0]).toMatchObject(SUGGESTED);
  expect(reached['classic.CwdChanged']?.[0]).toMatchObject(MOVE);
  expect(reached['classic.SessionStart']?.[0]).toMatchObject({ source: 'startup' });
  expect(reached['classic.UserPromptSubmit']?.[0]).toMatchObject({ prompt: 'Hello.' });
  expect(reached['classic.SessionEnd']?.[0]).toMatchObject({ reason: 'prompt_input_exit' });
  expect(reached['command.run']?.[0]).toMatchObject(COMMAND);
  expect(reached['command.run']?.slice(1)).toEqual(
    MODE_COMMANDS.map((typed) => expect.objectContaining(typed)),
  );
  expect(output.text).toBe('ok');
  expect(modeOutputs).toEqual(['ok', 'ok', 'ok']);
  expect(reached['turn.complete']).toEqual([ENDING, ANSWERED]);
  expect(ended.text).toBe('Done.');
  expect(answered.text).toBe('Done.');
  expect(suggested.isShown).toBe(true);
  expect(reached['prompt.suggest']?.[0]).toMatchObject({ text: 'Run the tests.' });
});
