import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fillPrompt, forgetChat, requestAnswer } from './bridgeSession';
import { openChatTab, type PlayedBridge, playBridge, settled } from './worktree/worktreeTestBridge';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  disposeTerminal: (id: string) => forgetChat(id),
  readTerminalTail: () => '',
  inputTerminal: () => {},
}));

let TAB = '';
let bridge: PlayedBridge;

async function answerFill(fields: object) {
  await vi.waitFor(() => expect(bridge.sent('fill_prompt').length).toBeGreaterThan(0));
  const command = bridge.sent('fill_prompt').at(-1);
  bridge.event({ kind: 'prompt_filled', requestId: command?.requestId, ...fields });
  await settled();
  return command;
}

beforeEach(async () => {
  TAB = openChatTab({}, '/work/answers');
  bridge = playBridge(TAB);
  bridge.hello();
  await settled();
});

afterEach(() => {
  vi.useRealTimers();
  forgetChat(TAB);
});

describe('fillPrompt', () => {
  it('sends only the text and the mode, under an id of its own', async () => {
    const filling = fillPrompt(TAB, 'read @a.rs ', 'replace');
    const command = await answerFill({ isFilled: true, refusal: null });
    expect(command).toEqual({
      type: 'fill_prompt',
      // This launch's own mark between the kind and the serial: no replayed answer settles it.
      requestId: expect.stringMatching(/^p-[0-9a-z]{6}-[0-9a-z]+$/),
      text: 'read @a.rs ',
      mode: 'replace',
    });
    expect(await filling).toBe('filled');
  });

  it.each([
    ['dialog', 'dialog'],
    ['draft', 'draft'],
    ['no_composer', 'unavailable'],
    ['unknown', 'unavailable'],
  ])('reads the refusal %s as %s', async (refusal, outcome) => {
    const filling = fillPrompt(TAB, 'x ', 'append');
    await answerFill({ isFilled: false, refusal });
    expect(await filling).toBe(outcome);
  });

  it('is unavailable when no answer comes in 5 s, or there is no bridge', async () => {
    vi.useFakeTimers();
    const filling = fillPrompt(TAB, 'x ', 'replace');
    await vi.advanceTimersByTimeAsync(5000);
    expect(await filling).toBe('unavailable');
    expect(await fillPrompt('no-such-tab', 'x ', 'replace')).toBe('unavailable');
  });
});

describe('answers to the view’s requests', () => {
  it('go only to a request of their own kind', async () => {
    const filling = fillPrompt(TAB, 'x ', 'replace');
    await vi.waitFor(() => expect(bridge.sent('fill_prompt')).toHaveLength(1));
    const requestId = bridge.sent('fill_prompt')[0]?.requestId;
    bridge.event({ kind: 'task_stop', requestId, task: 'bash_1', ok: true, text: '' });
    bridge.say({ type: 'files_failed', requestId });
    await settled();
    bridge.event({ kind: 'prompt_filled', requestId, isFilled: true, refusal: null });
    expect(await filling).toBe('filled');
  });

  it('are given up when the tab closes', async () => {
    const listing = requestAnswer(TAB, { type: 'list_files', query: '', limit: 12 }, 60_000);
    await settled();
    forgetChat(TAB);
    expect(await listing).toBeNull();
  });

  it('are given up when the bridge ends', async () => {
    const stopping = requestAnswer(TAB, { type: 'stop_task', task: 'bash_1' }, 60_000);
    await settled();
    bridge.end();
    expect(await stopping).toBeNull();
  });

  it('use ids the bridge accepts', async () => {
    void requestAnswer(TAB, { type: 'set_fast', isOn: true }, 1000);
    void requestAnswer(TAB, { type: 'set_output_style', name: 'Concise' }, 1000);
    void requestAnswer(TAB, { type: 'list_files', query: 'a', limit: 12 }, 1000);
    await settled();
    const ids = ['set_fast', 'set_output_style', 'list_files'].flatMap((type) =>
      bridge.sent(type).map((command) => command.requestId),
    );
    expect(ids).toHaveLength(3);
    for (const id of ids) expect(id).toMatch(/^[0-9a-z-]{1,40}$/);
    expect(new Set(ids).size).toBe(3);
  });
});
