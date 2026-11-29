import { describe, expect, it } from 'vitest';
import {
  addNotice,
  addOwnPrompt,
  announceWorktree,
  applyBridgeMessage,
  type ChatState,
  fallBack,
  INITIAL_CHAT,
  isBusy,
  markRequest,
  type PermissionState,
  seedHistory,
  setMode,
  showPane,
} from './chatModel';
import { type AttentionReason, EMPTY_ORG_STATUS, type MarketplaceState } from './org/orgStatus';
import type { BridgeMessage, ChatEvent, RequestKind } from './protocol';

const event = (value: ChatEvent): BridgeMessage => ({ type: 'event', event: value });
const permission = (id: string): BridgeMessage => ({
  type: 'permission',
  id,
  kind: 'permission',
  tool: 'Bash',
  input: {},
  canRemember: false,
});
const play = (messages: BridgeMessage[], from: ChatState = INITIAL_CHAT) =>
  messages.reduce(applyBridgeMessage, from);

describe('chat model', () => {
  it('joins streamed text of one block and starts anew for the next', () => {
    const state = play([
      event({ kind: 'turn_start', turn: 't' }),
      event({ kind: 'text', turn: 't', block: '0.0', text: 'Hel' }),
      event({ kind: 'text', turn: 't', block: '0.0', text: 'lo' }),
      event({ kind: 'text', turn: 't', block: '1.0', text: 'Again' }),
    ]);
    expect(state.isRunning).toBe(true);
    expect(state.items.map((item) => item.kind === 'assistant' && item.text)).toEqual([
      'Hello',
      'Again',
    ]);
  });

  it('settles a tool on its end, and marks a failure', () => {
    const state = play([
      event({ kind: 'tool_start', id: 'a', tool: 'Bash', input: { command: 'ls' }, agent: null }),
      event({
        kind: 'tool_end',
        id: 'a',
        isError: true,
        text: 'nope',
        agent: null,
        task: null,
        worktree: null,
      }),
    ]);
    expect(state.items[0]).toMatchObject({ kind: 'tool', state: 'error', output: 'nope' });
  });

  it('ends a turn with its open items settled and says why it failed', () => {
    const state = play([
      event({ kind: 'turn_start', turn: 't' }),
      event({ kind: 'tool_start', id: 'a', tool: 'Bash', input: {}, agent: null }),
      permission('1'),
      event({ kind: 'turn_end', turn: 't', reason: 'error', detail: 'weekly limit' }),
    ]);
    expect(state.isRunning).toBe(false);
    expect(state.items.map((item) => item.kind)).toEqual([
      'tool',
      'request',
      'notice',
      'turn_summary',
    ]);
    expect(state.items[0]).toMatchObject({ state: 'error' });
    expect(state.items[1]).toMatchObject({ state: 'cancelled' });
    expect(state.items[2]).toMatchObject({ code: 'turn_error', detail: 'weekly limit' });
  });

  it('calls a stopped turn stopped, and leaves no question behind it', () => {
    const state = play([
      event({ kind: 'turn_start', turn: 't' }),
      event({ kind: 'tool_start', id: 'a', tool: 'Bash', input: {}, agent: null }),
      permission('1'),
      { type: 'permission_cancel', id: '1', reason: 'aborted' },
      event({ kind: 'turn_end', turn: 't', reason: 'aborted', detail: '' }),
    ]);
    expect(state.items[0]).toMatchObject({ state: 'stopped' });
    expect(state.items[1]).toMatchObject({ state: 'cancelled' });
    expect(state.items[2]).toMatchObject({ code: 'turn_stopped' });
  });

  it('moves a waiting permission to the terminal when the bridge cancels it', () => {
    const state = play([
      permission('4'),
      { type: 'permission_cancel', id: '4', reason: 'terminal' },
    ]);
    expect(state.items[0]).toMatchObject({ state: 'moved' });
  });

  it('records the person answering', () => {
    const state = markRequest(play([permission('4')]), 'request-4', 'allowed');
    expect(state.items[0]).toMatchObject({ state: 'allowed' });
  });

  it('falls back to the terminal and leaves nothing waiting', () => {
    const active: ChatState = { ...INITIAL_CHAT, phase: 'active', pane: 'chat' };
    const state = fallBack(play([permission('4')], active), 'bridge_ended');
    expect(state).toMatchObject({ phase: 'unavailable', reason: 'bridge_ended', pane: 'terminal' });
    expect(state.items[0]).toMatchObject({ state: 'moved' });
  });

  it('lists a subagent and what it called as a task, under the call that started it', () => {
    const state = play([
      event({ kind: 'tool_start', id: 'call', tool: 'Agent', input: {}, agent: null }),
      event({
        kind: 'agent_start',
        tool: 'call',
        agent: 'a1',
        description: 'Count files',
        type: 'general-purpose',
        isBackground: false,
      }),
      event({ kind: 'tool_start', id: 'n1', tool: 'Bash', input: {}, agent: 'a1' }),
      event({
        kind: 'tool_end',
        id: 'n1',
        isError: false,
        text: 'ok',
        agent: 'a1',
        task: null,
        worktree: null,
      }),
      event({ kind: 'agent_end', agent: 'a1', reason: 'answer', answer: 'Twelve.' }),
      event({
        kind: 'tool_end',
        id: 'call',
        isError: false,
        text: 'x',
        agent: null,
        task: null,
        worktree: null,
      }),
    ]);
    expect(state.items).toHaveLength(1);
    expect(state.items[0]).toMatchObject({ state: 'done', isTask: true });
    expect(state.tasks).toMatchObject([
      {
        id: 'call',
        title: 'Count files',
        state: 'done',
        result: 'Twelve.',
        steps: [{ id: 'n1', state: 'done', output: 'ok' }],
      },
    ]);
  });

  it('gives each subagent what its own requests ran on, leaving the session’s own alone', () => {
    const spawn = (call: string, agent: string): BridgeMessage[] => [
      event({ kind: 'tool_start', id: call, tool: 'Agent', input: {}, agent: null }),
      event({
        kind: 'agent_start',
        tool: call,
        agent,
        description: agent,
        type: 'Explore',
        isBackground: true,
      }),
    ];
    const started = play([
      event({ kind: 'step', model: 'claude-fable-5-1', effort: 'xhigh' }),
      ...spawn('c1', 'a1'),
      ...spawn('c2', 'a2'),
    ]);
    const state = play(
      [
        event({ kind: 'agent_step', agent: 'a2', model: 'claude-haiku-5-5', effort: null }),
        event({ kind: 'agent_step', agent: 'a1', model: 'claude-sonnet-5-5', effort: 'low' }),
        event({ kind: 'agent_step', agent: 'a1', model: 'claude-opus-5-5', effort: 'high' }),
      ],
      started,
    );
    expect(state.tasks.map(({ id, model, effort }) => ({ id, model, effort }))).toEqual([
      { id: 'c1', model: 'claude-opus-5-5', effort: 'high' },
      { id: 'c2', model: 'claude-haiku-5-5', effort: null },
    ]);
    expect(state).toMatchObject({ model: 'claude-fable-5-1', effort: 'xhigh' });
  });

  it('lets a step of an agent it has no task for pass without a trace', () => {
    const started = play([
      event({ kind: 'tool_start', id: 'c1', tool: 'Agent', input: {}, agent: null }),
      event({
        kind: 'agent_start',
        tool: 'c1',
        agent: 'a1',
        description: 'Look',
        type: '',
        isBackground: false,
      }),
    ]);
    const after = applyBridgeMessage(
      started,
      event({ kind: 'agent_step', agent: 'stranger', model: 'claude-opus-5-5', effort: 'max' }),
    );
    expect(after).toBe(started);
    expect(after.tasks[0]).toMatchObject({ model: null, effort: null });
  });

  it('keeps a background task going past the end of its turn, and ends it on its own word', () => {
    const input = { command: 'make', description: 'Build', run_in_background: true };
    const started = play([
      event({ kind: 'turn_start', turn: 't' }),
      event({ kind: 'tool_start', id: 'b', tool: 'Bash', input, agent: null }),
      event({
        kind: 'tool_end',
        id: 'b',
        isError: false,
        text: 'running',
        agent: null,
        task: { id: 'shell', name: '' },
        worktree: null,
      }),
      event({ kind: 'turn_end', turn: 't', reason: 'answer', detail: '' }),
    ]);
    expect(started.tasks).toMatchObject([{ state: 'running', cliId: 'shell', result: '' }]);
    const ended = play(
      [
        event({
          kind: 'task_end',
          task: 'shell',
          tool: 'b',
          status: 'failed',
          summary: 'Background command "Build" failed (exit code 2)',
          result: 'boom',
        }),
      ],
      started,
    );
    expect(ended.tasks).toMatchObject([{ state: 'failed', result: 'boom' }]);
  });

  it('settles a subagent the turn was waiting for when the turn ends without it', () => {
    const state = play([
      event({ kind: 'turn_start', turn: 't' }),
      event({ kind: 'tool_start', id: 'a', tool: 'Agent', input: {}, agent: null }),
      event({ kind: 'turn_end', turn: 't', reason: 'aborted', detail: '' }),
    ]);
    expect(state.tasks).toMatchObject([{ state: 'stopped' }]);
  });

  it('moves a command to the tasks when the CLI sends it to the background midway', () => {
    const input = { command: 'sleep 999', description: 'Wait' };
    const state = play([
      event({ kind: 'tool_start', id: 'b', tool: 'Bash', input, agent: null }),
      event({
        kind: 'tool_end',
        id: 'b',
        isError: false,
        text: 'moved',
        agent: null,
        task: { id: 'shell', name: '' },
        worktree: null,
      }),
    ]);
    expect(state.items[0]).toMatchObject({ isTask: true });
    expect(state.tasks).toMatchObject([
      { id: 'b', kind: 'shell', title: 'Wait', state: 'running', cliId: 'shell' },
    ]);
  });

  it('stops every task when the session goes away', () => {
    const state = fallBack(
      play([event({ kind: 'tool_start', id: 'm', tool: 'Monitor', input: {}, agent: null })]),
      'bridge_ended',
    );
    expect(state.tasks).toMatchObject([{ state: 'stopped' }]);
  });

  it('turns a resumed session’s calls into finished tasks', () => {
    const state = seedHistory(
      INITIAL_CHAT,
      [
        {
          kind: 'tool',
          id: 'old',
          tool: 'Agent',
          input: { description: 'Look around' },
          state: 'done',
          output: 'Found it.',
        },
        { kind: 'tool', id: 'read', tool: 'Read', input: {}, state: 'done', output: '' },
      ],
      false,
      false,
    );
    expect(state.tasks).toMatchObject([
      { id: 'old', title: 'Look around', state: 'done', result: 'Found it.', startedAt: null },
    ]);
    expect(state.items[0]).toMatchObject({ isTask: true });
    expect(state.items[1]).not.toHaveProperty('isTask');
  });

  it('gives a prompt with images the previews waiting for it and drops the markers', () => {
    const state = play(
      [event({ kind: 'user', text: '[Image #1] what is this', origin: 'composer', images: 1 })],
      { ...INITIAL_CHAT, sentImages: ['blob:one', 'blob:later'] },
    );
    expect(state.items[0]).toMatchObject({ text: 'what is this', images: ['blob:one'] });
    expect(state.sentImages).toEqual(['blob:later']);
  });

  it('keeps usage, plan, model and effort as the session reports them', () => {
    const state = play([
      event({ kind: 'step', model: 'claude-opus-5-5', effort: 'xhigh' }),
      event({ kind: 'plan', items: [{ content: 'Do it', status: 'in_progress' }] }),
      event({
        kind: 'usage',
        usage: {
          contextTokens: 10,
          contextWindow: 100,
          contextPercent: 10,
          rateLimits: [],
          costUsd: 0.5,
        },
      }),
    ]);
    expect(state).toMatchObject({
      model: 'claude-opus-5-5',
      effort: 'xhigh',
      plan: [{ content: 'Do it', status: 'in_progress' }],
      usage: { contextPercent: 10, costUsd: 0.5 },
    });
    expect(state.items).toHaveLength(0);
  });

  it('counts a turn’s tokens: the exact figure when a request ends, an estimate until then', () => {
    const streaming = play([
      event({ kind: 'turn_start', turn: 't' }),
      event({ kind: 'text', turn: 't', block: '0', text: 'abcd' }),
      event({ kind: 'thinking', turn: 't', block: '1', text: 'ef' }),
    ]);
    expect(streaming).toMatchObject({ turnTokens: 0, streamChars: 6 });
    const finished = play(
      [event({ kind: 'tokens', output: 120 }), event({ kind: 'tokens', output: 30 })],
      streaming,
    );
    expect(finished).toMatchObject({ turnTokens: 150, streamChars: 0 });
    expect(play([event({ kind: 'turn_start', turn: 'u' })], finished)).toMatchObject({
      turnTokens: 0,
      streamChars: 0,
    });
  });

  it('keeps what the CLI offers to pick from', () => {
    const state = play([event({ kind: 'models', options: ['opus', 'haiku'] })]);
    expect(state.modelOptions).toEqual(['opus', 'haiku']);
  });

  it('starts with Ultracode off and nothing heard about it', () => {
    expect(INITIAL_CHAT).toMatchObject({
      isUltracode: false,
      isSwitchingUltracode: false,
      ultracodeReply: null,
    });
  });

  it('notes each Ultracode reply, without taking it for the outcome', () => {
    const first = play([event({ kind: 'ultracode', isOn: true, text: '' })]);
    expect(first).toMatchObject({
      isUltracode: false,
      ultracodeReply: { serial: 1, isOn: true, text: '' },
    });
    const second = play([event({ kind: 'ultracode', isOn: true, text: 'said' })], first);
    expect(second).toMatchObject({
      isUltracode: false,
      ultracodeReply: { serial: 2, isOn: true, text: 'said' },
    });
    expect(second.items).toHaveLength(0);
  });

  it('counts down what the CLI has yet to answer, and not below nothing', () => {
    const answer = event({ kind: 'ultracode', isOn: true, text: '' });
    const asked = { ...INITIAL_CHAT, ultracodeUnanswered: 2 };
    expect(play([answer], asked).ultracodeUnanswered).toBe(1);
    expect(play([answer, answer, answer], asked).ultracodeUnanswered).toBe(0);
  });

  it('stops counting on answers once events are lost', () => {
    const state = play([event({ kind: 'gap', lost: 3 })], {
      ...INITIAL_CHAT,
      ultracodeUnanswered: 1,
    });
    expect(state.ultracodeUnanswered).toBe(0);
  });

  it('tells a reply a switch was waiting for from one it was not', () => {
    const answer = event({ kind: 'ultracode', isOn: true, text: '' });
    expect(play([answer]).ultracodeReply?.isAwaited).toBe(false);
    expect(
      play([answer], { ...INITIAL_CHAT, isSwitchingUltracode: true }).ultracodeReply?.isAwaited,
    ).toBe(true);
  });

  describe('the report of `/effort`', () => {
    const report = (args: string) =>
      event({ kind: 'command_output', name: 'effort', args, text: '' });

    it('is hidden when a switch ran it, even after that switch gave up', () => {
      const unanswered = { ...INITIAL_CHAT, ultracodeUnanswered: 1 };
      for (const args of ['ultracode on', 'ultracode off', '']) {
        const state = play([report(args)], unanswered);
        expect(state.items).toHaveLength(0);
        expect(state.ultracodeReply).toBeNull();
      }
    });

    it('is shown, and noted for the screen to confirm, when the person typed it', () => {
      for (const [args, isOn] of [
        ['ultracode on', true],
        ['ultracode off', false],
        ['ULTRACODE  ON ', true],
        ['ultracode', null],
        ['', null],
      ] as const) {
        const state = play([report(args)]);
        expect(state.items, args).toHaveLength(1);
        expect(state.isUltracode, args).toBe(false);
        expect(state.ultracodeReply, args).toMatchObject({ isOn, text: '', isAwaited: false });
      }
    });

    it('is left alone when it was about something else, even with a switch unanswered', () => {
      const state = play([report('high')], { ...INITIAL_CHAT, ultracodeUnanswered: 1 });
      expect(state.items).toHaveLength(1);
      expect(state.ultracodeReply).toBeNull();
      expect(play([report('ultracodes')]).ultracodeReply).toBeNull();
    });
  });

  it('leaves Ultracode to the CLI’s words when another command runs', () => {
    const state = play([event({ kind: 'command_output', name: 'status', args: '', text: 'ok' })]);
    expect(state.items).toHaveLength(1);
    expect(state.ultracodeReply).toBeNull();
  });

  it('notes when a call started', () => {
    const state = [
      event({ kind: 'tool_start', id: 'a', tool: 'Read', input: {}, agent: null }),
    ].reduce((current, message) => applyBridgeMessage(current, message, 5000), INITIAL_CHAT);
    expect(state.items[0]).toMatchObject({ startedAt: 5000 });
  });

  it('keeps at most 2000 items', () => {
    let state = INITIAL_CHAT;
    for (let index = 0; index < 2100; index += 1) {
      state = applyBridgeMessage(
        state,
        event({ kind: 'user', text: String(index), origin: '', images: 0 }),
      );
    }
    expect(state.items).toHaveLength(2000);
    expect(state.items[0]).toMatchObject({ text: '100' });
  });

  it('gives each prompt the id the file has for it, oldest first and only when the words agree', () => {
    const ref = (n: number) => `00000000-0000-4000-8000-00000000000${n}`;
    let state = addOwnPrompt(
      addOwnPrompt(addOwnPrompt(INITIAL_CHAT, 'ok'), 'ok'),
      'second [Image #1] look',
    );
    state = play(
      [
        event({ kind: 'user_ref', ref: ref(1), text: 'ok' }),
        event({ kind: 'user_ref', ref: ref(9), text: 'something else' }),
        event({ kind: 'user_ref', ref: ref(2), text: 'ok' }),
        event({ kind: 'user_ref', ref: ref(2), text: 'ok' }),
        event({ kind: 'user_ref', ref: ref(3), text: 'second   look' }),
      ],
      state,
    );
    expect(state.items.map((item) => item.kind === 'user' && item.ref)).toEqual([
      ref(1),
      ref(2),
      ref(3),
    ]);
  });
});

describe('what a session says of its organization', () => {
  const ready = (
    pluginDir: string | null,
    marketplace: MarketplaceState | null = null,
  ): BridgeMessage => ({
    type: 'ready',
    pluginDir,
    rendezvous: '/r.json',
    cli: '2.1.325',
    marketplace,
  });
  const hello = (over: Partial<Extract<BridgeMessage, { type: 'hello' }>> = {}): BridgeMessage => ({
    type: 'hello',
    protocol: 2,
    cli: '2.1.325',
    model: null,
    effort: null,
    session: null,
    plugin: '0.1.3',
    tier: 'user',
    managed: null,
    baseRef: null,
    ...over,
  });
  const skipped = (isSkipped: boolean): BridgeMessage =>
    event({ kind: 'attention', reason: 'question', message: '', skipped: isSkipped });

  it('starts with nothing known and nothing waiting in the terminal', () => {
    expect(INITIAL_CHAT.org).toBe(EMPTY_ORG_STATUS);
    expect(INITIAL_CHAT.attention).toBeNull();
  });

  it('takes from ready what became of the managed directory and whether claude gets the plugin', () => {
    expect(play([ready('/p', 'installed')]).org).toEqual({
      ...EMPTY_ORG_STATUS,
      marketplace: 'installed',
      usesPluginDir: true,
    });
    expect(play([ready(null, 'current')]).org).toEqual({
      ...EMPTY_ORG_STATUS,
      marketplace: 'current',
      usesPluginDir: false,
    });
    expect(play([ready('/p')]).org).toEqual(EMPTY_ORG_STATUS);
  });

  it('takes from hello the plugin’s version, its tier and whether the session is managed', () => {
    const state = play([
      ready(null, 'repaired'),
      hello({ plugin: '0.1.3', tier: 'prepend', managed: true }),
    ]);
    expect(state.org).toEqual({
      pluginVersion: '0.1.3',
      tier: 'prepend',
      isManaged: true,
      marketplace: 'repaired',
      usesPluginDir: false,
      hasSkippedPrompt: false,
    });
  });

  it('takes a plugin that cannot tell at its word, and a later hello over an earlier one', () => {
    const unsure = play([hello({ plugin: null, tier: null, managed: null })]);
    expect(unsure.org).toEqual(EMPTY_ORG_STATUS);
    const sure = play([hello({ plugin: '0.1.4', tier: 'append', managed: false })], unsure);
    expect(sure.org).toMatchObject({ pluginVersion: '0.1.4', tier: 'append', isManaged: false });
    expect(play([hello({ plugin: null, tier: null, managed: null })], sure).org).toEqual(
      EMPTY_ORG_STATUS,
    );
  });

  it('leaves the conversation as it was', () => {
    const before = play([permission('1'), event({ kind: 'turn_start', turn: 't' })]);
    const after = play([ready('/p', 'current'), hello()], before);
    expect(after).toEqual({ ...before, org: after.org });
  });

  it('remembers for the rest of the session that a prompt was skipped', () => {
    const state = play([
      hello(),
      skipped(true),
      skipped(false),
      event({
        kind: 'tool_end',
        id: 'a',
        isError: false,
        text: '',
        agent: null,
        task: null,
        worktree: null,
      }),
      event({ kind: 'turn_end', turn: 't', reason: 'answer', detail: '' }),
      hello(),
    ]);
    expect(state.org).toMatchObject({ tier: 'user', hasSkippedPrompt: true });
    expect(fallBack(state, 'bridge_ended').org).toBe(state.org);
  });

  it('does not take a prompt the plugin did see for a skipped one', () => {
    const before = play([hello()]);
    expect(play([skipped(false)], before).org).toBe(before.org);
  });
});

describe('a prompt waiting in the terminal', () => {
  const attention = (reason: AttentionReason, message = ''): BridgeMessage =>
    event({ kind: 'attention', reason, message, skipped: false });
  const waiting = play([attention('question', 'Which database?')]);

  it('says what Claude Code waits for, and only the latest', () => {
    expect(waiting.attention).toEqual({ reason: 'question', message: 'Which database?' });
    expect(play([attention('permission')], waiting).attention).toEqual({
      reason: 'permission',
      message: '',
    });
  });

  it.each<[string, BridgeMessage]>([
    [
      'a call ends',
      event({
        kind: 'tool_end',
        id: 'a',
        isError: false,
        text: '',
        agent: null,
        task: null,
        worktree: null,
      }),
    ],
    [
      'a subagent’s call ends',
      event({
        kind: 'tool_end',
        id: 'n',
        isError: true,
        text: '',
        agent: 'a1',
        task: null,
        worktree: null,
      }),
    ],
    ['the turn ends', event({ kind: 'turn_end', turn: 't', reason: 'answer', detail: '' })],
    ['the turn is stopped', event({ kind: 'turn_end', turn: 't', reason: 'aborted', detail: '' })],
    ['Claude writes on', event({ kind: 'text', turn: 't', block: '0.0', text: 'So' })],
    ['a request reaches the view', permission('9')],
  ])('is over once %s', (_name, message) => {
    expect(play([message], waiting).attention).toBeNull();
  });

  it('stays through what does not move the session on', () => {
    const state = play(
      [
        event({ kind: 'thinking', turn: 't', block: '0.0', text: 'Hm' }),
        event({ kind: 'tool_start', id: 'a', tool: 'Bash', input: {}, agent: null }),
        event({ kind: 'turn_start', turn: 'u' }),
        event({ kind: 'step', model: 'claude-opus-5-5', effort: null }),
        event({ kind: 'tokens', output: 3 }),
        event({ kind: 'plan', items: [] }),
        event({ kind: 'user', text: 'hi', origin: 'composer', images: 0 }),
        event({ kind: 'notice', code: 'submit_failed', detail: '' }),
        event({ kind: 'permission_settled', id: '1', outcome: 'ask', reason: '' }),
        { type: 'permission_cancel', id: '1', reason: 'terminal' },
      ],
      waiting,
    );
    expect(state.attention).toEqual(waiting.attention);
  });

  it('is over when the terminal is shown, and not when the chat is', () => {
    expect(showPane(waiting, 'chat')).toMatchObject({ pane: 'chat', attention: waiting.attention });
    expect(showPane(waiting, 'terminal')).toMatchObject({ pane: 'terminal', attention: null });
  });

  it('is over when the session goes away', () => {
    expect(fallBack(waiting, 'bridge_ended').attention).toBeNull();
  });

  it('can wait again after it was over', () => {
    const again = play(
      [event({ kind: 'turn_end', turn: 't', reason: 'answer', detail: '' }), attention('plan')],
      waiting,
    );
    expect(again.attention).toEqual({ reason: 'plan', message: '' });
  });
});

describe('an answer the hooks beneath overruled', () => {
  const request = (id: string, kind: RequestKind): BridgeMessage => ({
    type: 'permission',
    id,
    kind,
    tool: kind === 'question' ? 'AskUserQuestion' : kind === 'plan' ? 'ExitPlanMode' : 'Bash',
    input: {},
    canRemember: false,
  });
  const settled = (id: string, outcome: 'denied' | 'ask', reason = ''): BridgeMessage =>
    event({ kind: 'permission_settled', id, outcome, reason });

  it('marks what the person allowed as refused, and keeps their answer beside it', () => {
    const allowed = markRequest(play([permission('7')]), 'request-7', 'allowed');
    const state = play([settled('7', 'denied', 'Refused by policy.')], allowed);
    expect(state.items[0]).toMatchObject({
      id: 'request-7',
      state: 'allowed',
      settled: { outcome: 'denied', reason: 'Refused by policy.' },
    });
  });

  it.each<RequestKind>(['question', 'plan'])(
    'marks an answered %s that Claude Code asks again in the terminal',
    (kind) => {
      const answered = markRequest(play([request('8', kind)]), 'request-8', 'allowed', 'Postgres');
      const state = play([settled('8', 'ask', 'Confirm in the terminal.')], answered);
      expect(state.items[0]).toMatchObject({
        request: kind,
        state: 'allowed',
        summary: 'Postgres',
        settled: { outcome: 'ask', reason: 'Confirm in the terminal.' },
      });
    },
  );

  it('touches only the request it names', () => {
    const both = markRequest(
      markRequest(play([permission('1'), permission('2')]), 'request-1', 'allowed'),
      'request-2',
      'allowed',
    );
    const state = play([settled('2', 'denied'), settled('unknown', 'denied')], both);
    expect(state.items[0]).not.toHaveProperty('settled');
    expect(state.items[1]).toMatchObject({ settled: { outcome: 'denied', reason: '' } });
    expect(state.items).toHaveLength(2);
  });

  it('says nothing of a request the person did not allow', () => {
    const pending = play([permission('3')]);
    expect(play([settled('3', 'denied')], pending).items[0]).not.toHaveProperty('settled');
    for (const answer of ['denied', 'moved', 'cancelled'] satisfies PermissionState[]) {
      const state = play([settled('3', 'denied')], markRequest(pending, 'request-3', answer));
      expect(state.items[0], answer).not.toHaveProperty('settled');
      expect(state.items[0], answer).toMatchObject({ state: answer });
    }
  });

  it('takes the latest word on a request', () => {
    const allowed = markRequest(play([request('5', 'plan')]), 'request-5', 'allowed');
    const state = play([settled('5', 'ask', 'first'), settled('5', 'denied', 'then')], allowed);
    expect(state.items[0]).toMatchObject({ settled: { outcome: 'denied', reason: 'then' } });
  });
});

describe('worktrees in a conversation', () => {
  const PATH = '/repo/.claude/worktrees/fix-login';
  const WORKTREE = { path: PATH, branch: 'worktree-fix-login' };
  const NO_WORK = { changes: 0, insertions: 0, deletions: 0, ahead: 0 };
  const start = (id: string, tool: string, input: unknown = {}, agent: string | null = null) =>
    event({ kind: 'tool_start', id, tool, input, agent });
  const end = (
    id: string,
    over: Partial<Extract<ChatEvent, { kind: 'tool_end' }>> = {},
  ): BridgeMessage =>
    event({
      kind: 'tool_end',
      id,
      isError: false,
      text: '',
      agent: null,
      task: null,
      worktree: null,
      ...over,
    });
  const created = {
    change: 'created',
    name: 'fix-login',
    branch: 'worktree-fix-login',
    base: 'fresh',
    defaultBranch: 'main',
  } as const;

  it('starts in none, with nothing known of the base and no row yet', () => {
    expect(INITIAL_CHAT).toMatchObject({
      worktree: null,
      baseRef: null,
      hasAnnouncedWorktree: false,
    });
  });

  it('takes the base the session’s settings name from hello', () => {
    const hello = (baseRef: 'fresh' | 'head' | null): BridgeMessage => ({
      type: 'hello',
      protocol: 2,
      cli: '2.1.325',
      model: null,
      effort: null,
      session: null,
      plugin: '0.1.4',
      tier: 'user',
      managed: null,
      baseRef,
    });
    expect(play([hello('head')]).baseRef).toBe('head');
    expect(play([hello('head'), hello(null)]).baseRef).toBeNull();
  });

  it('puts the row that says it started in a worktree first, and only once', () => {
    const said = play([event({ kind: 'turn_start', turn: 't' }), start('a', 'Bash')]);
    const announced = announceWorktree(said, created);
    expect(announced.hasAnnouncedWorktree).toBe(true);
    expect(announced.items.map((item) => item.kind)).toEqual(['worktree', 'tool']);
    expect(announced.items[0]).toEqual({ kind: 'worktree', id: 'worktree-start', ...created });
    expect(announceWorktree(announced, { ...created, change: 'opened', base: null })).toBe(
      announced,
    );
  });

  it('keeps the row out of a conversation that started over', () => {
    const cleared = play(
      [event({ kind: 'command_output', name: 'clear', args: '', text: '' })],
      announceWorktree(INITIAL_CHAT, created),
    );
    expect(cleared.items).toEqual([]);
    expect(announceWorktree(cleared, created)).toBe(cleared);
  });

  it('replaces Claude’s own call to enter a worktree with a row that keeps its id', () => {
    const state = play([
      start('before', 'Bash'),
      start('enter', 'EnterWorktree', { name: 'asked-for' }),
      end('before'),
      end('enter', { text: 'Created worktree', worktree: WORKTREE }),
    ]);
    expect(state.items).toHaveLength(2);
    expect(state.items[0]).toMatchObject({ kind: 'tool', id: 'before', state: 'done' });
    expect(state.items[1]).toEqual({
      kind: 'worktree',
      id: 'enter',
      change: 'entered',
      name: 'fix-login',
      branch: 'worktree-fix-login',
      base: null,
      defaultBranch: null,
    });
  });

  it('shows the call as running until it ends', () => {
    const state = play([start('enter', 'EnterWorktree', { name: 'x' })]);
    expect(state.items[0]).toMatchObject({ kind: 'tool', tool: 'EnterWorktree', state: 'running' });
  });

  it('names the worktree by what the call asked for when its result names none', () => {
    const named = play([start('a', 'EnterWorktree', { name: 'asked-for' }), end('a')]);
    expect(named.items[0]).toMatchObject({ change: 'entered', name: 'asked-for', branch: null });
    const unnamed = play([start('a', 'EnterWorktree', {}), end('a')]);
    expect(unnamed.items[0]).toMatchObject({ change: 'entered', name: '', branch: null });
  });

  it('replaces the call to leave with a row that names the worktree the session was in', () => {
    const inside: ChatState = {
      ...INITIAL_CHAT,
      worktree: {
        ...WORKTREE,
        name: 'fix-login',
        isManaged: true,
        changes: 0,
        insertions: 0,
        deletions: 0,
        ahead: 0,
      },
    };
    const state = play([start('exit', 'ExitWorktree', { action: 'keep' }), end('exit')], inside);
    expect(state.items).toEqual([
      {
        kind: 'worktree',
        id: 'exit',
        change: 'left',
        name: 'fix-login',
        branch: 'worktree-fix-login',
        base: null,
        defaultBranch: null,
      },
    ]);
    const outside = play([start('exit', 'ExitWorktree', { action: 'keep' }), end('exit')]);
    expect(outside.items[0]).toMatchObject({ kind: 'worktree', change: 'left', name: '' });
  });

  it('leaves a failed call the failed tool row it is', () => {
    const state = play([
      start('enter', 'EnterWorktree', { name: 'x' }),
      end('enter', { isError: true, text: 'not a git repository', worktree: WORKTREE }),
    ]);
    expect(state.items[0]).toMatchObject({
      kind: 'tool',
      tool: 'EnterWorktree',
      state: 'error',
      output: 'not a git repository',
    });
    expect(state.items[0]).not.toHaveProperty('blocked');
  });

  it('leaves a subagent’s own move among the subagent’s steps', () => {
    const state = play([
      start('call', 'Agent', { description: 'Look' }),
      event({
        kind: 'agent_start',
        tool: 'call',
        agent: 'a1',
        description: 'Look',
        type: 'Explore',
        isBackground: false,
      }),
      start('enter', 'EnterWorktree', { name: 'x' }, 'a1'),
      end('enter', { agent: 'a1', worktree: WORKTREE }),
    ]);
    expect(state.items.map((item) => item.kind)).toEqual(['tool']);
    expect(state.tasks[0]?.steps).toMatchObject([{ id: 'enter', state: 'done' }]);
  });

  it('marks a call the worktree’s isolation refused, on the main thread and in a subagent', () => {
    const refusal =
      'Edit was blocked: this session is isolated in the worktree /repo/.claude/worktrees/x';
    const state = play([
      start('edit', 'Edit', { file_path: '/repo/a.ts' }),
      end('edit', { isError: true, text: refusal }),
      start('other', 'Bash', { command: 'false' }),
      end('other', { isError: true, text: 'exit 1' }),
      start('fine', 'Bash', { command: 'echo is isolated in the worktree' }),
      end('fine', { text: 'is isolated in the worktree' }),
    ]);
    expect(state.items[0]).toMatchObject({ state: 'error', blocked: 'worktree', output: refusal });
    expect(state.items[1]).not.toHaveProperty('blocked');
    expect(state.items[2]).not.toHaveProperty('blocked');

    const nested = play([
      start('call', 'Agent', { description: 'Look' }),
      event({
        kind: 'agent_start',
        tool: 'call',
        agent: 'a1',
        description: 'Look',
        type: 'Explore',
        isBackground: false,
      }),
      start('n', 'Bash', {}, 'a1'),
      end('n', { agent: 'a1', isError: true, text: 'The path resolved to the shared checkout' }),
    ]);
    expect(nested.tasks[0]?.steps[0]).toMatchObject({ state: 'error', blocked: 'worktree' });
  });

  it('labels a subagent with the branch of the worktree it works in', () => {
    const running = play([
      start('call', 'Agent', { description: 'Look', isolation: 'worktree' }),
      event({
        kind: 'agent_start',
        tool: 'call',
        agent: 'a1',
        description: 'Look',
        type: 'Explore',
        isBackground: false,
      }),
    ]);
    expect(running.tasks[0]?.branch).toBeNull();
    const unknown = play(
      [event({ kind: 'agent_worktree', agent: 'a1', path: PATH, branch: null })],
      running,
    );
    expect(unknown).toBe(running);
    const told = play(
      [event({ kind: 'agent_worktree', agent: 'a1', path: PATH, branch: 'worktree-agent-a1' })],
      running,
    );
    expect(told.tasks[0]?.branch).toBe('worktree-agent-a1');
    const ended = play([end('call', { text: 'done', worktree: WORKTREE })], told);
    expect(ended.tasks[0]).toMatchObject({ state: 'done', branch: 'worktree-fix-login' });
    const unnamed = play([end('call', { worktree: { path: PATH, branch: null } })], running);
    expect(unnamed.tasks[0]?.branch).toBe('fix-login');
  });

  it('does not label a subagent that works in the conversation’s own worktree', () => {
    const running = play([
      start('call', 'Agent', { description: 'Look' }),
      event({
        kind: 'agent_start',
        tool: 'call',
        agent: 'a1',
        description: 'Look',
        type: 'Explore',
        isBackground: false,
      }),
    ]);
    const inWorktree: ChatState = {
      ...running,
      worktree: { ...WORKTREE, name: 'fix-login', isManaged: true, ...NO_WORK },
    };
    const told = play(
      [event({ kind: 'agent_worktree', agent: 'a1', path: `${PATH}/src`, branch: 'other' })],
      inWorktree,
    );
    expect(told).toBe(inWorktree);
    const ended = play([end('call', { text: 'done', worktree: WORKTREE })], inWorktree);
    expect(ended.tasks[0]).toMatchObject({ state: 'done', branch: null });
  });

  it('only notes the session’s directory, and leaves its worktree to the bridge', () => {
    const before = play([event({ kind: 'turn_start', turn: 't' })]);
    const after = play([event({ kind: 'cwd', cwd: PATH })], before);
    expect(after).toEqual({ ...before, sessionCwd: PATH });
    expect(play([event({ kind: 'cwd', cwd: PATH })], after)).toBe(after);
  });
});

describe('round two of the chat view', () => {
  const start = (id: string, tool = 'Bash') =>
    event({ kind: 'tool_start', id, tool, input: {}, agent: null });
  const end = (id: string, detail?: object, fields: object = {}) =>
    event({
      kind: 'tool_end',
      id,
      isError: false,
      text: '',
      agent: null,
      task: null,
      worktree: null,
      ...(detail ? { detail: detail as never } : {}),
      ...fields,
    });
  const BASH = {
    kind: 'bash' as const,
    stdout: 'ok',
    stderr: '',
    isInterrupted: false,
    note: '',
    cutChars: 0,
  };
  const IMAGE = { kind: 'image' as const, mediaType: 'image/png' as const, data: 'AAAA', bytes: 3 };

  it('keeps when a call ended and what it gave back', () => {
    const state = applyBridgeMessage(
      applyBridgeMessage(INITIAL_CHAT, start('a'), 1000),
      end('a', BASH),
      4200,
    );
    expect(state.items[0]).toMatchObject({ startedAt: 1000, endedAt: 4200, detail: BASH });
  });

  it('keeps the details of the newest 200 calls only, and the bytes of the newest 20 images', () => {
    const messages: BridgeMessage[] = [];
    for (let index = 0; index < 230; index += 1) {
      messages.push(start(`t${index}`), end(`t${index}`, index % 2 === 0 ? IMAGE : BASH));
    }
    const tools = play(messages).items.filter((item) => item.kind === 'tool');
    const detailed = tools.filter((item) => item.detail);
    expect(detailed).toHaveLength(200);
    expect(tools[29]?.detail).toBeUndefined();
    expect(tools[30]?.detail).toBeDefined();
    const withData = tools.filter((item) => item.detail?.kind === 'image' && item.detail.data);
    expect(withData).toHaveLength(20);
    expect(withData[0]?.id).toBe('t190');
    expect(tools[188]?.detail).toMatchObject({ kind: 'image', data: null });
  });

  it('is busy from a hand-over until its turn starts, and free again whenever it cannot start', () => {
    const handed: ChatState = { ...INITIAL_CHAT, awaitingTurn: true };
    expect(isBusy(handed)).toBe(true);
    expect(isBusy(INITIAL_CHAT)).toBe(false);
    expect(isBusy(undefined)).toBe(false);
    const started = play([event({ kind: 'turn_start', turn: 't' })], handed);
    expect(started).toMatchObject({ awaitingTurn: false, isRunning: true });
    expect(isBusy(started)).toBe(true);
    for (const message of [
      event({ kind: 'turn_end', turn: 't', reason: 'end', detail: '' }),
      event({ kind: 'notice', code: 'submit_failed', detail: '' }),
      event({ kind: 'gap', lost: 2 }),
    ]) {
      expect(play([message], handed).awaitingTurn, JSON.stringify(message)).toBe(false);
    }
    expect(addNotice(handed, 'image_failed', '').awaitingTurn).toBe(false);
    expect(addNotice(handed, 'turn_error', '').awaitingTurn).toBe(true);
    expect(fallBack(handed, 'bridge_ended')).toMatchObject({ awaitingTurn: false, waiting: [] });
  });

  it('marks the row the CLI reports for a batch handed over from the list, and only that one', () => {
    const user = (text: string) => event({ kind: 'user', text, origin: 'composer', images: 0 });
    const handed: ChatState = { ...INITIAL_CHAT, awaitingTurn: true, isQueuedHandover: true };
    const reported = play([user('later')], handed);
    expect(reported.items[0]).toMatchObject({ kind: 'user', text: 'later', fromQueue: true });
    expect(reported.isQueuedHandover).toBe(false);
    expect(play([user('later'), user('typed')], handed).items[1]).not.toHaveProperty('fromQueue');
    expect(play([user('now')]).items[0]).not.toHaveProperty('fromQueue');
    expect(addOwnPrompt(INITIAL_CHAT, 'now').items[0]).not.toHaveProperty('fromQueue');
  });

  it('forgets that the hand-over came from the list wherever the hand-over ends', () => {
    const handed: ChatState = { ...INITIAL_CHAT, awaitingTurn: true, isQueuedHandover: true };
    for (const message of [
      event({ kind: 'turn_start', turn: 't' }),
      event({ kind: 'turn_end', turn: 't', reason: 'end', detail: '' }),
      event({ kind: 'notice', code: 'submit_failed', detail: '' }),
      event({ kind: 'gap', lost: 2 }),
    ]) {
      expect(play([message], handed).isQueuedHandover, JSON.stringify(message)).toBe(false);
    }
    expect(addNotice(handed, 'image_failed', '').isQueuedHandover).toBe(false);
    expect(addNotice(handed, 'turn_error', '').isQueuedHandover).toBe(true);
    expect(fallBack(handed, 'bridge_ended').isQueuedHandover).toBe(false);
  });

  it('remembers the mode the tab was in before plan mode', () => {
    const planning = setMode(setMode(INITIAL_CHAT, 'auto'), 'plan');
    expect(planning).toMatchObject({ mode: 'plan', modeBeforePlan: 'auto' });
    expect(setMode(planning, 'plan')).toBe(planning);
    expect(setMode(planning, 'acceptEdits').modeBeforePlan).toBe('auto');
    expect(INITIAL_CHAT.modeBeforePlan).toBeNull();
  });

  it('gives a permission request its suggestions, none when the line had none', () => {
    const suggestion = { type: 'setMode' as const, mode: 'auto', destination: 'session' as const };
    const asked: BridgeMessage = {
      type: 'permission',
      id: '7',
      kind: 'permission',
      tool: 'Bash',
      input: {},
      canRemember: true,
      suggestions: [suggestion, null],
    };
    const state = play([asked, permission('8')]);
    expect(state.items.map((item) => item.kind === 'request' && item.suggestions)).toEqual([
      [suggestion, null],
      [],
    ]);
  });

  it('lets a new turn end the offer to rewind the conversation', () => {
    const offered: ChatState = {
      ...INITIAL_CHAT,
      pendingRewind: { promptId: 'user-1', ref: 'r', text: 'x' },
    };
    expect(play([event({ kind: 'turn_start', turn: 't' })], offered).pendingRewind).toBeNull();
  });
});
