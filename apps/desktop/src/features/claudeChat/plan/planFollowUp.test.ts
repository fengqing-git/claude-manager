import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { forgetChat } from '../bridgeSession';
import type { ChatMode } from '../chatModel';
import { useChatStore } from '../chatStore';
import {
  openChatTab,
  type PlayedBridge,
  playBridge,
  settled,
} from '../worktree/worktreeTestBridge';
import { approvePlan, defaultPlanFollowMode } from './planFollowUp';

const CYCLE: ChatMode[] = ['default', 'acceptEdits', 'plan', 'auto'];
const LABELS: Partial<Record<ChatMode, string>> = {
  default: '? for shortcuts',
  acceptEdits: '⏵⏵ accept edits on (shift+tab to cycle)',
  plan: '⏸ plan mode on (shift+tab to cycle)',
  auto: '⏵⏵ auto mode on (shift+tab to cycle)',
};

const cli = vi.hoisted(() => ({ mode: 'plan' as string, isReadable: true, presses: 0 }));

vi.mock('@/features/terminal/terminalRegistry', () => ({
  disposeTerminal: (id: string) => forgetChat(id),
  readTerminalTail: () =>
    cli.isReadable
      ? ['─'.repeat(40), '❯ ', '─'.repeat(40), `  ${LABELS[cli.mode as ChatMode]}`].join('\n')
      : '',
  inputTerminal: (_id: string, data: string) => {
    if (data !== '\u001b[Z') return;
    cli.presses += 1;
    cli.mode = CYCLE[(CYCLE.indexOf(cli.mode as ChatMode) + 1) % CYCLE.length] as string;
  },
}));

let TAB = '';
let bridge: PlayedBridge;
const chat = () => useChatStore.getState().chats[TAB];
const request = () => chat()?.items.find((item) => item.id === 'request-7');

/** Claude asks to leave plan mode with a plan, from inside its `ExitPlanMode` call. */
function askPlan() {
  bridge.event({ kind: 'turn_start', turn: 't1' });
  bridge.event({
    kind: 'tool_start',
    id: 'exit-1',
    tool: 'ExitPlanMode',
    input: { plan: '1. a' },
    agent: null,
  });
  bridge.say({
    type: 'permission',
    id: '7',
    kind: 'plan',
    tool: 'ExitPlanMode',
    input: { plan: '1. a' },
  });
}

function endCall(isError = false) {
  bridge.event({ kind: 'tool_end', id: 'exit-1', isError, text: '', agent: null });
}

beforeEach(async () => {
  vi.useFakeTimers();
  cli.mode = 'plan';
  cli.isReadable = true;
  cli.presses = 0;
  TAB = openChatTab({}, '/work/plan');
  bridge = playBridge(TAB);
  bridge.hello();
  await settled();
  useChatStore.getState().setMode(TAB, 'auto');
  useChatStore.getState().setMode(TAB, 'plan');
});

afterEach(async () => {
  vi.useRealTimers();
  for (const id of Object.keys(useTerminalStore.getState().tabs)) forgetChat(id);
  useTerminalStore.getState().closeAll();
  await settled();
});

describe('the mode after a plan', () => {
  it('starts as the mode before plan mode when it is one of the three, else accept edits', () => {
    expect(defaultPlanFollowMode(TAB)).toBe('auto');
    useChatStore.getState().setMode(TAB, 'bypass');
    useChatStore.getState().setMode(TAB, 'plan');
    expect(defaultPlanFollowMode(TAB)).toBe('acceptEdits');
    expect(defaultPlanFollowMode('no-such-tab')).toBe('acceptEdits');
  });
});

describe('approvePlan', () => {
  it('approves, and switches to the chosen mode once the plan call ended well', async () => {
    askPlan();
    const done = approvePlan(TAB, 'request-7', 'acceptEdits');
    expect(bridge.sent('answer').at(-1)).toMatchObject({ id: '7', decision: 'allow' });
    expect(request()).toMatchObject({ state: 'allowed', planMode: 'acceptEdits' });
    await vi.advanceTimersByTimeAsync(500);
    expect(cli.presses).toBe(0);
    // The CLI leaves plan mode as the call ends.
    cli.mode = 'default';
    endCall();
    await vi.advanceTimersByTimeAsync(2000);
    expect(await done).toBe('done');
    expect(cli.mode).toBe('acceptEdits');
    expect(chat()?.mode).toBe('acceptEdits');
  });

  it('switches nothing when the hooks beneath overruled the approval', async () => {
    askPlan();
    const done = approvePlan(TAB, 'request-7', 'auto');
    bridge.event({ kind: 'permission_settled', id: '7', outcome: 'denied', reason: 'policy' });
    endCall(true);
    await vi.advanceTimersByTimeAsync(100);
    expect(await done).toBe('not_switched');
    expect(cli.presses).toBe(0);
  });

  it('switches nothing when the plan call failed', async () => {
    askPlan();
    const done = approvePlan(TAB, 'request-7', 'auto');
    endCall(true);
    await vi.advanceTimersByTimeAsync(100);
    expect(await done).toBe('not_switched');
    expect(chat()?.items.some((item) => item.kind === 'notice')).toBe(false);
  });

  it('says so when the mode could not be switched', async () => {
    askPlan();
    const done = approvePlan(TAB, 'request-7', 'auto');
    cli.isReadable = false;
    endCall();
    await vi.advanceTimersByTimeAsync(5000);
    expect(await done).toBe('mode_failed');
    expect(chat()?.items.at(-1)).toMatchObject({
      kind: 'notice',
      code: 'plan_mode_failed',
      detail: 'auto',
    });
  });

  it('gives up after 15 s, and presses no key once it has', async () => {
    askPlan();
    const done = approvePlan(TAB, 'request-7', 'auto');
    await vi.advanceTimersByTimeAsync(15_000);
    expect(await done).toBe('mode_failed');
    expect(chat()?.items.at(-1)).toMatchObject({ code: 'plan_mode_failed' });
    cli.mode = 'default';
    endCall();
    await vi.advanceTimersByTimeAsync(5000);
    expect(cli.presses).toBe(0);
  });
});
