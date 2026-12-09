import { screen, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { groupRows, lastPromptBefore, segmentRows, TranscriptFrame } from './ChatTranscript';
import type { ChatItem } from './chatModel';
import { CrewCardsScope } from './crew/crewCardsScope';

const prompt = (id: string, text = id): ChatItem => ({ kind: 'user', id, text, images: [] });
const reply = (id: string, text = id): ChatItem => ({ kind: 'assistant', id, text });
const tool = (id: string): ChatItem => ({
  kind: 'tool',
  id,
  tool: 'Read',
  input: {},
  state: 'done',
  output: '',
});

function frame(items: readonly ChatItem[], isRunning: boolean, crewCards = false) {
  const view = (
    <TranscriptFrame
      tabId="tab"
      rows={groupRows(items, crewCards)}
      isRunning={isRunning}
      isLive
      onShowTerminal={() => {}}
    />
  );
  return renderWithProviders(crewCards ? <CrewCardsScope>{view}</CrewCardsScope> : view);
}

describe('segmentRows', () => {
  it('keeps each prompt apart and gathers what answers it into one turn', () => {
    const segments = segmentRows(
      groupRows([reply('early'), prompt('p1'), reply('a'), tool('t'), reply('b'), prompt('p2')]),
    );
    expect(segments.map((segment) => (segment.kind === 'turn' ? segment.key : 'prompt'))).toEqual([
      'turn-start',
      'prompt',
      'turn-p1',
      'prompt',
    ]);
    expect(segments[2]).toMatchObject({ rows: [{ id: 'a' }, { id: 't' }, { id: 'b' }] });
  });

  it('names a turn after the prompt before it, so new rows keep it in place', () => {
    const before = segmentRows(groupRows([prompt('p1'), reply('a')]));
    const after = segmentRows(groupRows([prompt('p1'), reply('a'), tool('t'), reply('b')]));
    expect(before[1]).toMatchObject({ key: 'turn-p1' });
    expect(after[1]).toMatchObject({ key: 'turn-p1' });
  });
});

describe('a sliding window', () => {
  const conversation = groupRows([
    prompt('p1'),
    reply('a1'),
    reply('a2'),
    reply('a3'),
    prompt('p2'),
    reply('b'),
  ]);
  const window = (from: number) =>
    segmentRows(conversation.slice(from), lastPromptBefore(conversation, from));

  it('keeps a turn’s key when its prompt slides out of view', () => {
    const keys = (from: number) =>
      window(from).flatMap((segment) => (segment.kind === 'turn' ? [segment.key] : []));
    expect(keys(0)).toEqual(['turn-p1', 'turn-p2']);
    expect(keys(1)).toEqual(['turn-p1', 'turn-p2']);
    expect(keys(2)).toEqual(['turn-p1', 'turn-p2']);
  });

  it('still answers a prompt that slid out of view', () => {
    expect(window(2)[0]).toMatchObject({ kind: 'turn', key: 'turn-p1', answers: true });
  });

  it('finds no prompt when none came before', () => {
    expect(lastPromptBefore(conversation, 0)).toBeNull();
    expect(lastPromptBefore(conversation, 5)).toBe('p2');
  });
});

describe('what came before the first prompt', () => {
  const notice: ChatItem = { kind: 'notice', id: 'n', code: 'history_partial', detail: '' };

  it('is no reply, so it has nothing to act on', () => {
    const [first] = segmentRows(groupRows([notice, reply('early'), prompt('p1'), reply('a')]));
    expect(first).toMatchObject({ kind: 'turn', key: 'turn-start', answers: false });
  });

  it('gets no row of actions, while the turn after the first prompt does', async () => {
    frame(
      [notice, reply('early', 'before any prompt'), prompt('p1', 'hi'), reply('a', 'answer')],
      false,
    );
    const log = await screen.findByRole('log');
    // The prompt's own row and the reply's: none for what came before.
    expect(within(log).getAllByRole('button', { name: '複製' })).toHaveLength(2);
  });

  it('keeps the actions of a turn whose prompt is above the window', async () => {
    const replies = Array.from({ length: 160 }, (_, index) => reply(`r${index}`, `piece ${index}`));
    frame([prompt('p1', 'long one'), ...replies], false);
    const log = await screen.findByRole('log');
    expect(within(log).queryByText('long one')).not.toBeInTheDocument();
    expect(within(log).getAllByRole('button', { name: '複製' })).toHaveLength(1);
  });
});

describe('message actions under messages', () => {
  it('puts a row of actions under every prompt and under every finished turn', async () => {
    frame([prompt('p1', 'hello'), reply('a', 'first'), tool('t'), reply('b', 'second')], false);
    const log = await screen.findByRole('log');
    const copies = within(log).getAllByRole('button', { name: '複製' });
    expect(copies).toHaveLength(2);
  });

  it('leaves the running turn without one: its status line holds that space', async () => {
    frame([prompt('p1'), reply('a'), prompt('p2'), reply('b')], true);
    const log = await screen.findByRole('log');
    // Two prompts and the first turn: the second turn is still going.
    expect(within(log).getAllByRole('button', { name: '複製' })).toHaveLength(3);
  });

  it('copies all a turn said, not just its last piece', async () => {
    const { user, connection } = frame(
      [prompt('p1'), reply('a', 'first'), tool('t'), reply('b', 'second')],
      false,
    );
    const copied = vi.spyOn(connection.host, 'copyText').mockResolvedValue();
    const log = await screen.findByRole('log');
    const [, turnCopy] = within(log).getAllByRole('button', { name: '複製' });
    await user.click(turnCopy as HTMLElement);
    expect(copied).toHaveBeenCalledWith('first\n\nsecond');
  });
});

describe('rows this round adds', () => {
  const request = (over: Partial<Extract<ChatItem, { kind: 'request' }>>): ChatItem => ({
    kind: 'request',
    id: 'r',
    request: 'permission',
    tool: 'Bash',
    input: { command: 'npm test' },
    canRemember: true,
    state: 'allowed',
    summary: '',
    suggestions: [],
    ...over,
  });

  it('draws a message that waited for its turn in the waiting look, settling into a bubble', async () => {
    frame(
      [{ ...prompt('p1', 'queued words'), fromQueue: true } as ChatItem, prompt('p2', 'typed')],
      false,
    );
    const log = await screen.findByRole('log');
    const queued = within(log).getByText('queued words').closest('[data-from-queue]');
    expect(queued).not.toBeNull();
    expect(within(log).getByText('typed').closest('[data-from-queue]')).toBeNull();
  });

  it('keeps a line for a remembered yes, and says when the mode after a plan did not switch', async () => {
    frame(
      [
        prompt('p1'),
        request({ summary: '這段對話都允許 Bash(npm test)' }),
        { kind: 'notice', id: 'n', code: 'plan_mode_failed', detail: 'acceptEdits' },
      ],
      false,
    );
    const log = await screen.findByRole('log');
    expect(within(log).getByText('已允許：這段對話都允許 Bash(npm test)')).toBeInTheDocument();
    expect(
      within(log).getByText(
        '計畫已核准，但沒能切換到「自動接受編輯」。請用輸入框下方的模式選單切換。',
      ),
    ).toBeInTheDocument();
  });

  it('keeps an answered plan folded in the conversation', async () => {
    const { user } = frame(
      [
        prompt('p1'),
        request({
          request: 'plan',
          tool: 'ExitPlanMode',
          input: { plan: '1. first step' },
          planMode: 'default',
        }),
      ],
      false,
    );
    const log = await screen.findByRole('log');
    const head = within(log).getByRole('button', { name: '計畫 · 已核准 · 之後用「手動核准」' });
    expect(within(log).queryByText('first step')).toBeNull();
    await user.click(head);
    expect(within(log).getByText('first step')).toBeInTheDocument();
  });
});

describe('駕駛員’s crew calls', () => {
  const crew = (id: string, name: string, input: unknown): ChatItem => ({
    kind: 'tool',
    id,
    tool: `mcp__crew__${name}`,
    input,
    state: 'done',
    output: '',
  });

  it('draw a card, the smaller calls as one line, and the turn’s actions', async () => {
    frame(
      [
        prompt('p1', 'split it'),
        crew('d1', 'start', { tasks: [{ title: '修正登入頁', member: '前端' }] }),
        crew('w1', 'members', {}),
        crew('w2', 'members', {}),
        reply('a', 'both done'),
      ],
      false,
      true,
    );
    const log = await screen.findByRole('log');
    const card = await within(log).findByText('已派出 1 個任務');
    expect(card.closest('[data-item-id]')?.getAttribute('data-item-id')).toBe('d1');
    expect(within(log).getAllByText(/（2 次）/)).toHaveLength(1);
    // The prompt's own row and the turn's.
    expect(within(log).getAllByRole('button', { name: '複製' })).toHaveLength(2);
  });

  it('from before crews read in plain words, and their news as the app’s', async () => {
    frame(
      [
        prompt('p1', 'split it'),
        {
          ...crew('d1', 'x', {}),
          tool: 'mcp__team__delegate',
          input: { account: 'Lucky', title: '登入頁' },
        } as ChatItem,
        prompt('n1', '[Collaboration update]\n\nTask t7k2a "登入頁" — Lucky finished.'),
        reply('a', 'done'),
      ],
      false,
    );
    const log = await screen.findByRole('log');
    expect(
      await within(log).findByRole('button', { name: /把「登入頁」交給 Lucky/ }),
    ).toBeVisible();
    expect(within(log).getByRole('button', { name: '任務有新消息' })).toBeVisible();
    expect(within(log).queryByText(/Collaboration update/)).toBeNull();
  });
});
