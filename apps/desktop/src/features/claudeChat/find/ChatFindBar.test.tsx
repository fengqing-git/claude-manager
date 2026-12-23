import { act, screen, waitFor } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { groupRows, TranscriptFrame } from '../ChatTranscript';
import { type ChatItem, INITIAL_CHAT } from '../chatModel';
import { useChatStore } from '../chatStore';
import { ChatFindBar } from './ChatFindBar';
import { useFindStore } from './findStore';
import { ACTIVE_MARK, MARK } from './useFindHighlights';
import { firstActive, keptActive, olderActive } from './useTranscriptFind';

const TAB = 'tab';
const FIELD = { name: '在對話中尋找' };

const prompt = (id: string, text = id): ChatItem => ({ kind: 'user', id, text, images: [] });
const reply = (id: string, text = id): ChatItem => ({ kind: 'assistant', id, text });
const lines = (count: number, at: number, text: string) =>
  Array.from({ length: count }, (_, index) => (index === at ? text : `line ${index + 1}`)).join(
    '\n',
  );

/** A needle in each kind of fold: a closed look-only line, thinking, a long output, a long diff. */
const FOLDED: readonly ChatItem[] = [
  prompt('p1', 'find it'),
  {
    kind: 'tool',
    id: 'r1',
    tool: 'Read',
    input: { file_path: '/w/main.rs' },
    state: 'done',
    output: 'fn main() { needle }',
  },
  reply('a1', 'Read it.'),
  { kind: 'thinking', id: 'th1', text: 'thinking about the needle', startedAt: 0, endedAt: 1 },
  reply('a2', 'Next.'),
  {
    kind: 'tool',
    id: 'b1',
    tool: 'Bash',
    input: { command: 'cat build.log' },
    state: 'done',
    output: lines(60, 49, 'found needle here'),
  },
  reply('a3', 'Then.'),
  {
    kind: 'tool',
    id: 'w1',
    tool: 'Write',
    input: { file_path: '/w/notes.md', content: lines(60, 29, 'a needle line') },
    state: 'done',
    output: '',
  },
  reply('a4', 'All done.'),
];

const NO_ITEMS: readonly ChatItem[] = [];

function seed(items: readonly ChatItem[]) {
  useChatStore.setState({
    chats: { [TAB]: { ...INITIAL_CHAT, phase: 'active', pane: 'chat', items } },
  });
}

/** The conversation of the tab's chat, and the bar the "open find" button opens over it. */
function Harness() {
  const [isOpen, setIsOpen] = useState(false);
  const items = useChatStore((state) => state.chats[TAB]?.items ?? NO_ITEMS);
  return (
    <>
      <button type="button" onClick={() => setIsOpen(true)}>
        open find
      </button>
      <TranscriptFrame
        tabId={TAB}
        rows={groupRows(items)}
        isRunning={false}
        isLive
        onShowTerminal={() => {}}
      />
      {isOpen && <ChatFindBar tabId={TAB} onClose={() => setIsOpen(false)} />}
    </>
  );
}

async function open(items: readonly ChatItem[] = FOLDED) {
  seed(items);
  const rendered = renderWithProviders(<Harness />);
  await rendered.user.click(await screen.findByRole('button', { name: 'open find' }));
  const field = await screen.findByRole('textbox', FIELD);
  return { ...rendered, field };
}

/** The marks as the highlight API is given them; there is none in a test. */
function stubHighlights() {
  const registry = new Map<string, { ranges: Range[]; priority: number }>();
  vi.stubGlobal('CSS', { highlights: registry });
  vi.stubGlobal(
    'Highlight',
    class {
      priority = 0;
      ranges: Range[];
      constructor(...ranges: Range[]) {
        this.ranges = ranges;
      }
    },
  );
  const marked = (name: string) => registry.get(name)?.ranges.map((range) => range.toString());
  return { registry, marked };
}

beforeEach(() => useFindStore.setState({ finds: {} }));
afterEach(() => vi.unstubAllGlobals());

describe('the count', () => {
  it('starts at the first match and wraps both ways', async () => {
    const { user, field } = await open();
    expect(field).toHaveFocus();
    await user.type(field, 'NEEDLE');
    expect(await screen.findByText('第 1 個，共 4 個')).toBeInTheDocument();
    await user.keyboard('{Enter}{Enter}{Enter}');
    expect(screen.getByText('第 4 個，共 4 個')).toBeInTheDocument();
    await user.keyboard('{Enter}');
    expect(screen.getByText('第 1 個，共 4 個')).toBeInTheDocument();
    await user.keyboard('{Shift>}{Enter}{/Shift}');
    expect(screen.getByText('第 4 個，共 4 個')).toBeInTheDocument();
  });

  it('steps with the buttons and with ⌘G and ⇧⌘G from the field', async () => {
    pretendPlatform('mac');
    const { user, field } = await open();
    await user.type(field, 'needle');
    await screen.findByText('第 1 個，共 4 個');
    await user.click(screen.getByRole('button', { name: '下一個' }));
    expect(screen.getByText('第 2 個，共 4 個')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '上一個' }));
    expect(screen.getByText('第 1 個，共 4 個')).toBeInTheDocument();
    await user.click(field);
    await user.keyboard('{Meta>}g{/Meta}');
    expect(screen.getByText('第 2 個，共 4 個')).toBeInTheDocument();
    await user.keyboard('{Shift>}{Meta>}g{/Meta}{/Shift}');
    expect(screen.getByText('第 1 個，共 4 個')).toBeInTheDocument();
  });

  it('says when nothing matches, and nothing for blank words', async () => {
    const { user, field } = await open();
    await user.type(field, 'haystack');
    expect(await screen.findByText('沒有符合的結果')).toBeInTheDocument();
    await user.clear(field);
    await user.type(field, '   ');
    await waitFor(() => expect(screen.queryByText('沒有符合的結果')).toBeNull());
    expect(screen.getByRole('button', { name: '下一個' })).toBeDisabled();
  });

  it('says more than 2000 when there are more than it keeps', async () => {
    const { user, field } = await open([prompt('p1'), reply('a', 'needle '.repeat(2001))]);
    await user.type(field, 'needle');
    expect(await screen.findByText('超過 2000 個')).toBeInTheDocument();
  });

  it('follows the conversation as it grows, keeping the match it is on', async () => {
    const { user, field } = await open();
    await user.type(field, 'needle');
    await screen.findByText('第 1 個，共 4 個');
    await user.keyboard('{Enter}');
    act(() => seed([...FOLDED, reply('a5', 'one more needle')]));
    expect(await screen.findByText('第 2 個，共 5 個')).toBeInTheDocument();
  });
});

describe('a jump to a match', () => {
  it('opens whatever hides it: a line of calls, thinking, a long output, a folded diff', async () => {
    const { user, field } = await open();
    expect(screen.queryByText('fn main() { needle }')).toBeNull();
    await user.type(field, 'needle');
    await screen.findByText('第 1 個，共 4 個');
    expect(screen.getByText('fn main() { needle }')).toBeInTheDocument();

    expect(screen.queryByText('thinking about the needle')).toBeNull();
    await user.keyboard('{Enter}');
    expect(screen.getByText('thinking about the needle')).toBeInTheDocument();

    expect(screen.queryByText(/found needle here/)).toBeNull();
    await user.keyboard('{Enter}');
    expect(screen.getByText(/found needle here/)).toBeInTheDocument();

    expect(screen.queryByText('a needle line')).toBeNull();
    await user.keyboard('{Enter}');
    expect(screen.getByText('a needle line')).toBeInTheDocument();

    // Opened, it stays open as the find moves on.
    await user.keyboard('{Enter}');
    expect(screen.getByText('thinking about the needle')).toBeInTheDocument();
  });

  it.each([
    ['one of several', 2, {}],
    [
      'one that went on in the background',
      1,
      { output: 'Command running in background with ID: b1.' },
    ],
    ['one of several that did', 2, { output: 'Command running in background with ID: b1.' }],
  ])(
    'marks what Claude said %s is for, where the line tells the command',
    async (_, count, over) => {
      const { marked } = stubHighlights();
      const calls = Array.from(
        { length: count },
        (_, at): ChatItem => ({
          kind: 'tool',
          id: `b${at}`,
          tool: 'Bash',
          input: { command: `pnpm serve needle-${at}`, description: `Serve needle ${at}` },
          state: 'done',
          output: '',
          ...over,
        }),
      );
      const { user, field } = await open([prompt('p1'), ...calls, reply('a1', 'Done.')]);
      await user.type(field, `needle ${count - 1}`);
      await screen.findByText('第 1 個，共 1 個');
      expect(marked(ACTIVE_MARK)).toEqual([`needle ${count - 1}`]);
      expect(document.querySelector('[data-find-flash]')).toBeNull();
      // Its words and its command, each once.
      await user.clear(field);
      await user.type(field, 'needle');
      await screen.findByText(`第 1 個，共 ${count * 2} 個`);
      for (let step = 1; step < count * 2; step += 1) await user.keyboard('{Enter}');
      await waitFor(() => expect(marked(MARK)).toHaveLength(count * 2 - 1));
      expect(marked(ACTIVE_MARK)).toEqual(['needle']);
    },
  );

  it('opens an answered plan and a slash command’s folded output', async () => {
    const { user, field } = await open([
      prompt('p1'),
      { kind: 'command', id: 'c1', name: 'context', text: lines(10, 7, 'a needle in output') },
      reply('a1', 'Planned.'),
      {
        kind: 'request',
        id: 'q1',
        request: 'plan',
        tool: 'ExitPlanMode',
        input: { plan: '1. sharpen the needle' },
        canRemember: false,
        state: 'allowed',
        summary: '',
        suggestions: [],
        planMode: 'default',
      },
    ]);
    await user.type(field, 'needle');
    await screen.findByText('第 1 個，共 2 個');
    expect(screen.getByText(/a needle in output/)).toBeInTheDocument();
    expect(screen.queryByText(/sharpen the needle/)).toBeNull();
    await user.keyboard('{Enter}');
    expect(screen.getByText(/sharpen the needle/)).toBeInTheDocument();
  });

  it('draws the earlier rows a match is in', async () => {
    const replies = Array.from({ length: 160 }, (_, index) => reply(`r${index}`, `piece ${index}`));
    const { user, field } = await open([
      prompt('p1'),
      reply('first', 'the needle at the start'),
      ...replies,
    ]);
    expect(screen.queryByText('the needle at the start')).toBeNull();
    await user.type(field, 'needle');
    await screen.findByText('第 1 個，共 1 個');
    expect(screen.getByText('the needle at the start')).toBeInTheDocument();
  });

  it('flashes the row where the words cannot be marked', async () => {
    const { user, field } = await open();
    await user.type(field, 'needle');
    await screen.findByText('第 1 個，共 4 個');
    const flashed = document.querySelector('[data-find-flash]');
    expect(flashed?.getAttribute('data-item-id')?.split(' ')).toContain('r1');
  });

  it('marks the words with the highlight API where there is one, and clears them on close', async () => {
    const { registry, marked } = stubHighlights();
    const { user, field } = await open();
    await user.type(field, 'needle');
    await screen.findByText('第 1 個，共 4 個');
    expect(marked(ACTIVE_MARK)).toEqual(['needle']);
    expect(registry.get(ACTIVE_MARK)?.priority).toBe(1);
    expect(registry.get(MARK)?.ranges).toEqual([]);
    expect(document.querySelector('[data-find-flash]')).toBeNull();

    await user.keyboard('{Enter}');
    await waitFor(() => expect(registry.get(MARK)?.ranges).toHaveLength(1));

    await user.keyboard('{Escape}');
    await waitFor(() => expect(registry.size).toBe(0));
  });
});

describe('closing', () => {
  it('puts the keyboard back where it was and ends the find', async () => {
    const { user, field } = await open();
    await user.type(field, 'needle');
    await screen.findByText('第 1 個，共 4 個');
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('textbox', FIELD)).toBeNull();
    expect(screen.getByRole('button', { name: 'open find' })).toHaveFocus();
    expect(useFindStore.getState().finds[TAB]).toBeUndefined();
  });

  it('closes from its button too', async () => {
    const { user } = await open();
    await user.click(screen.getByRole('button', { name: '關閉尋找列' }));
    expect(screen.queryByRole('textbox', FIELD)).toBeNull();
    act(() => {});
    expect(useFindStore.getState().finds[TAB]).toBeUndefined();
  });
});

describe('which match a query starts at', () => {
  const order = new Map([
    ['a', 0],
    ['b', 1],
    ['c', 2],
  ]);
  const matches = [
    { itemId: 'a', index: 0 },
    { itemId: 'c', index: 0 },
    { itemId: 'c', index: 1 },
  ];

  it('is the first one at or after the first row on screen', () => {
    expect(firstActive(matches, order, 0)).toBe(0);
    expect(firstActive(matches, order, 1)).toBe(1);
    expect(firstActive(matches, order, 2)).toBe(1);
  });

  it('is the last one when every match is above the screen', () => {
    expect(firstActive(matches, order, Number.POSITIVE_INFINITY)).toBe(2);
  });

  it('stays on the same match as the conversation grows', () => {
    const find = {
      query: 'x',
      foundQuery: 'x',
      matches,
      isCapped: false,
      active: 2,
      revealed: null,
      earlier: 'none',
      isLooking: false,
    } as const;
    expect(keptActive(find, [{ itemId: 'a', index: 0 }, ...matches])).toBe(3);
  });

  it('is the nearest of what came in further back, and none below', () => {
    expect(olderActive(matches, order, 2)).toBe(0);
    expect(olderActive(matches.slice(1), order, 1)).toBe(-1);
    // What it began from is not there any more: nothing says what is older.
    expect(olderActive(matches, order, -1)).toBe(-1);
  });
});
