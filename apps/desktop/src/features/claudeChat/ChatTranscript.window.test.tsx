import { act, fireEvent, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ChatTranscript } from './ChatTranscript';
import { type ChatItem, INITIAL_CHAT } from './chatModel';
import { useChatStore } from './chatStore';
import { addItems, patchChat, setRunning } from './chatTestKit';
import { longChatItems } from './transcript/fixtures/longChat';

const drawnReplies = vi.hoisted(() => [] as string[]);

vi.mock('./Markdown', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./Markdown')>();
  return {
    ...actual,
    Markdown: (props: Parameters<typeof actual.Markdown>[0]) => {
      drawnReplies.push(props.text);
      return actual.Markdown(props);
    },
  };
});

const TAB = 'tab';

function seed(items: readonly ChatItem[]) {
  useChatStore.setState({
    chats: { [TAB]: { ...INITIAL_CHAT, phase: 'active', pane: 'chat', items } },
  });
}

/** The reply streaming so far, as the daemon's projection replaces its last row. */
function streamed(text: string) {
  act(() => {
    const items = useChatStore.getState().chats[TAB]?.items ?? [];
    patchChat(TAB, { items: [...items.slice(0, -1), { kind: 'assistant', id: 'live-0', text }] });
  });
}

/** The transcript as the chat view draws it: running while the store says a turn runs. */
function Live() {
  const isRunning = useChatStore((state) => state.chats[TAB]?.isRunning === true);
  return (
    <ChatTranscript tabId={TAB} isRunning={isRunning} isAwaiting={false} onShowTerminal={noop} />
  );
}

function noop() {}

/** Hundreds of rows are drawn for each: a second or two alone, over 12 s on a busy machine. */
const LONG = { timeout: 60_000 };

const promptsDrawn = () => document.querySelectorAll('[data-item-id^="user-"]').length;

beforeEach(() => {
  drawnReplies.length = 0;
});

afterEach(() => {
  useChatStore.setState({ chats: {} });
});

describe('a long conversation that streams', LONG, () => {
  it('draws only the reply a chunk grows, not every row on screen', async () => {
    seed(longChatItems(400));
    renderWithProviders(<Live />);
    await screen.findByRole('log');
    expect(drawnReplies.length).toBeGreaterThan(40);
    act(() => {
      addItems(
        TAB,
        { kind: 'user', id: 'user-live', text: 'Keep going.', images: [] },
        { kind: 'assistant', id: 'live-0', text: 'First ' },
      );
      setRunning(TAB, true);
    });
    drawnReplies.length = 0;
    let text = 'First ';
    for (const word of ['words ', 'of ', 'the ', 'reply ', 'stream']) {
      text += word;
      streamed(text);
    }
    expect(drawnReplies).toEqual([
      'First words ',
      'First words of ',
      'First words of the ',
      'First words of the reply ',
      'First words of the reply stream',
    ]);
  });
});

describe('the rows drawn of a long conversation', LONG, () => {
  let top = 0;
  beforeEach(() => {
    top = 0;
    vi.spyOn(HTMLElement.prototype, 'scrollHeight', 'get').mockReturnValue(100_000);
    vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(600);
    vi.spyOn(HTMLElement.prototype, 'scrollTop', 'get').mockImplementation(() => top);
    vi.spyOn(HTMLElement.prototype, 'scrollTop', 'set').mockImplementation((value: number) => {
      top = value;
    });
  });

  const scrollTo = (scroller: Element, value: number) => {
    top = value;
    fireEvent.scroll(scroller);
  };

  it('shrink back to the latest ones once the reader returns to the end', async () => {
    seed(longChatItems(2000));
    renderWithProviders(<Live />);
    const scroller = (await screen.findByRole('log')).closest('.scroller');
    if (!scroller) throw new Error('no scroller');
    const latest = promptsDrawn();

    scrollTo(scroller, 0);
    fireEvent.click(screen.getByRole('button', { name: '顯示更早的內容' }));
    fireEvent.click(screen.getByRole('button', { name: '顯示更早的內容' }));
    const expanded = promptsDrawn();
    expect(expanded).toBeGreaterThan(latest);

    // Reading on through what came before keeps it drawn.
    scrollTo(scroller, 40_000);
    expect(promptsDrawn()).toBe(expanded);

    scrollTo(scroller, 100_000 - 600);
    expect(promptsDrawn()).toBe(latest);
    expect(top).toBe(100_000);
    expect(screen.getByRole('button', { name: '顯示更早的內容' })).toBeInTheDocument();
  });

  it('shrink back when the reader jumps to the latest', async () => {
    seed(longChatItems(2000));
    renderWithProviders(<Live />);
    const scroller = (await screen.findByRole('log')).closest('.scroller');
    if (!scroller) throw new Error('no scroller');
    const latest = promptsDrawn();

    scrollTo(scroller, 0);
    fireEvent.click(screen.getByRole('button', { name: '顯示更早的內容' }));
    expect(promptsDrawn()).toBeGreaterThan(latest);
    fireEvent.click(screen.getByRole('button', { name: '跳到最新' }));
    expect(promptsDrawn()).toBe(latest);
  });
});
