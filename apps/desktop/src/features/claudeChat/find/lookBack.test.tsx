// Find goes on through what is not loaded yet: the real transcript, its older pages brought by hand.
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ErrorCode } from '@/gen/proto';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ChatTranscript } from '../ChatTranscript';
import { useChatStore } from '../chatStore';
import { createDaemonChat } from '../viewer/daemonState';
import { changeDaemonChat, daemonChatOf, feedViewer, putDaemonChat } from '../viewer/daemonStore';
import { chatRef, DaemonLog, iso, START_MS } from '../viewer/fixtures/daemonLog';
import { userBody } from '../viewer/fixtures/messages';
import { endViewer } from '../viewer/viewerOver';
import { INITIAL_VIEW } from '../viewer/viewState';
import { ChatFindBar } from './ChatFindBar';
import { useFindStore } from './findStore';

const TAB = 'tab';
const LOOKING = '正在往前找…';
const NOT_SEARCHED = '更早的內容還沒有找';
const NONE = '沒有符合的結果';

function Harness() {
  const [isOpen, setIsOpen] = useState(true);
  return (
    <>
      <ChatTranscript tabId={TAB} isRunning={false} isAwaiting={false} onShowTerminal={() => {}} />
      {isOpen && <ChatFindBar tabId={TAB} onClose={() => setIsOpen(false)} />}
    </>
  );
}

/** The conversation as it opens, `said` its latest words; all else is a page away, at `p1`. */
async function open(...said: string[]) {
  const log = new DaemonLog();
  for (const [at, words] of said.entries()) log.add(`user-${at}`, userBody(words));
  putDaemonChat(
    TAB,
    createDaemonChat(chatRef(), { ...INITIAL_VIEW, phase: 'active', pane: 'chat' }),
  );
  feedViewer(TAB, { kind: 'opened', opened: log.opened(200, 'p1') });
  const { user } = renderWithProviders(<Harness />);
  const field = await screen.findByRole('textbox', { name: '在對話中尋找' });
  /** Types it, and waits for the pause after which all of it is looked for. */
  const lookFor = async (words: string) => {
    await user.type(field, words);
    await waitFor(() => expect(queryOf(TAB)).toBe(words));
  };
  /** Said just now, below all there is. */
  const say = (id: string, words: string) => {
    log.add(id, userBody(words));
    act(() => feedViewer(TAB, { kind: 'events', batch: log.batch() }));
  };
  return { user, field, lookFor, say };
}

const queryOf = (tabId: string) => useFindStore.getState().finds[tabId]?.query;

/** The cursor of the page on its way; null while none is asked for. */
const awaited = () => daemonChatOf(TAB)?.viewer.loadingEarlier ?? null;
const jumpedTo = () => useFindStore.getState().finds[TAB]?.revealed?.itemId ?? null;

/** The page asked for comes, older than all before it. */
function bring(said: readonly string[], earlier?: string) {
  const cursor = awaited();
  if (cursor === null) throw new Error('no page was asked for');
  const items = said.map((words, at) => ({
    id: `${cursor}-${at}`,
    order: at,
    at: iso(START_MS),
    body: userBody(words),
  }));
  act(() => {
    feedViewer(TAB, { kind: 'earlier', cursor, page: { items, ...(earlier ? { earlier } : {}) } });
  });
}

function fail(code: ErrorCode) {
  act(() => {
    feedViewer(TAB, { kind: 'earlierFailed', cursor: awaited() ?? '', code });
  });
}

beforeEach(() => {
  useFindStore.setState({ finds: {} });
  useChatStore.setState({ chats: {}, viewers: {} });
});
afterEach(() => {
  vi.restoreAllMocks();
  useChatStore.setState({ chats: {}, viewers: {} });
});

describe('what the loaded part does not have', () => {
  it('is looked for page by page further back, and gone to where it is', async () => {
    const { lookFor } = await open('hello');
    expect(awaited()).toBeNull();
    await lookFor('needle');
    expect(await screen.findByText(LOOKING)).toBeInTheDocument();
    expect(awaited()).toBe('p1');
    bring(['nothing here'], 'p2');
    expect(awaited()).toBe('p2');
    expect(screen.getByText(LOOKING)).toBeInTheDocument();
    expect(screen.queryByText(NONE)).toBeNull();
    bring(['a needle', 'one more needle', 'then nothing'], 'p3');
    // The nearest one, and no further.
    expect(screen.getByText('第 2 個，共 2 個')).toBeInTheDocument();
    expect(jumpedTo()).toBe('p2-1');
    expect(awaited()).toBeNull();
    expect(screen.queryByText(LOOKING)).toBeNull();
    expect(screen.getByText(NOT_SEARCHED)).toBeInTheDocument();
  });

  it('is said not to be there only once all was looked through', async () => {
    const { user, field, lookFor } = await open('hello');
    await lookFor('needle');
    await screen.findByText(LOOKING);
    bring(['nothing here'], 'p2');
    expect(screen.queryByText(NONE)).toBeNull();
    bring(['the beginning']);
    expect(screen.getByText(NONE)).toBeInTheDocument();
    expect(screen.queryByText(LOOKING)).toBeNull();
    expect(awaited()).toBeNull();
    // Another query starts from what is loaded by now.
    await user.clear(field);
    await lookFor('beginning');
    expect(await screen.findByText('第 1 個，共 1 個')).toBeInTheDocument();
  });

  it('is said to be left out where the view has no room for more', async () => {
    const { lookFor } = await open('hello');
    act(() =>
      changeDaemonChat(TAB, (state) => ({
        ...state,
        viewer: { ...state.viewer, earlier: null, isCut: true },
      })),
    );
    await lookFor('needle');
    expect(await screen.findByText(NONE)).toBeInTheDocument();
    expect(screen.getByText('更早的內容沒有找，可以到終端機看')).toBeInTheDocument();
  });

  it('is asked for again when it could not be loaded', async () => {
    const { user, field, lookFor } = await open('hello');
    await lookFor('needle');
    await screen.findByText(LOOKING);
    fail('internal');
    expect(screen.getByText('更早的內容沒能載入，那裡沒有找')).toBeInTheDocument();
    expect(screen.queryByText(NONE)).toBeNull();
    expect(awaited()).toBeNull();
    await user.click(screen.getByRole('button', { name: '重試' }));
    expect(screen.getByText(LOOKING)).toBeInTheDocument();
    expect(field).toHaveFocus();
    bring(['a needle']);
    expect(screen.getByText('第 1 個，共 1 個')).toBeInTheDocument();
    expect(jumpedTo()).toBe('p1-0');
  });

  it('is gone to as well where a page had failed before it was looked for', async () => {
    const { user, lookFor } = await open('hello', 'a needle');
    await user.click(screen.getByRole('button', { name: '顯示更早的內容' }));
    fail('internal');
    await lookFor('needle');
    expect(await screen.findByText('第 1 個，共 1 個')).toBeInTheDocument();
    expect(jumpedTo()).toBe('user-1');
    const bar = within(
      screen.getByRole('textbox', { name: '在對話中尋找' }).closest('search') as HTMLElement,
    );
    await user.click(bar.getByRole('button', { name: '重試' }));
    expect(screen.getByText(LOOKING)).toBeInTheDocument();
    bring(['an old needle', 'nothing here'], 'p2');
    expect(screen.getByText('第 1 個，共 2 個')).toBeInTheDocument();
    expect(jumpedTo()).toBe('p1-0');
    expect(awaited()).toBeNull();
  });

  it('is still looked for further back when it is said once more meanwhile', async () => {
    const { lookFor, say } = await open('hello');
    await lookFor('needle');
    await screen.findByText(LOOKING);
    say('new', 'a needle just now');
    expect(await screen.findByText('第 1 個，共 1 個')).toBeInTheDocument();
    expect(screen.getByText(LOOKING)).toBeInTheDocument();
    expect(jumpedTo()).toBeNull();
    bring(['nothing here'], 'p2');
    expect(awaited()).toBe('p2');
    bring(['an old needle'], 'p3');
    expect(screen.getByText('第 1 個，共 2 個')).toBeInTheDocument();
    expect(jumpedTo()).toBe('p2-0');
    expect(screen.queryByText(LOOKING)).toBeNull();
    expect(awaited()).toBeNull();
  });
});

describe('a conversation that is over', () => {
  it('says when the earlier part can be seen, and asks for none of it', async () => {
    const { user, field, lookFor } = await open('a needle');
    act(() =>
      changeDaemonChat(TAB, (state) => ({ ...state, viewer: endViewer(state.viewer, START_MS) })),
    );
    await lookFor('needle');
    expect(await screen.findByText('第 1 個，共 1 個')).toBeInTheDocument();
    await user.clear(field);
    await lookFor('thread');
    expect(await screen.findByText(NONE)).toBeInTheDocument();
    // Said above the messages, and in the bar.
    expect(screen.getAllByText('啟動帳號後能看更早的')).toHaveLength(2);
    expect(screen.queryByRole('button', { name: '重試' })).toBeNull();
    expect(screen.queryByRole('button', { name: '往前找' })).toBeNull();
    await user.keyboard('{Enter}');
    expect(awaited()).toBeNull();
    expect(screen.queryByText(LOOKING)).toBeNull();
  });
});

describe('looking further back', () => {
  it('stops when asked to, moves nothing any more, and goes on from Enter', async () => {
    const { user, field, lookFor } = await open('hello');
    await lookFor('needle');
    await screen.findByText(LOOKING);
    await user.click(screen.getByRole('button', { name: '停止' }));
    expect(field).toHaveFocus();
    expect(screen.getByText(NOT_SEARCHED)).toBeInTheDocument();
    // The page on its way still comes, and is the last one.
    bring(['nothing here'], 'p2');
    await act(() => new Promise((resolve) => setTimeout(resolve, 200)));
    expect(awaited()).toBeNull();
    expect(screen.queryByText(NONE)).toBeNull();
    await user.keyboard('{Enter}');
    expect(awaited()).toBe('p2');
    await user.click(screen.getByRole('button', { name: '停止' }));
    bring(['a needle'], 'p3');
    expect(await screen.findByText('第 1 個，共 1 個')).toBeInTheDocument();
    expect(jumpedTo()).toBeNull();
    await user.keyboard('{Enter}');
    expect(jumpedTo()).toBe('p2-0');
  });

  it('stops for what is still being typed, too', async () => {
    const { user, field, lookFor } = await open('hello');
    await lookFor('needl');
    expect(screen.getByText(LOOKING)).toBeInTheDocument();
    await user.type(field, 'e');
    await user.click(screen.getByRole('button', { name: '停止' }));
    await act(() => new Promise((resolve) => setTimeout(resolve, 200)));
    expect(queryOf(TAB)).toBe('needle');
    expect(screen.queryByText(LOOKING)).toBeNull();
    expect(screen.getByText(NOT_SEARCHED)).toBeInTheDocument();
  });

  // A second Esc would reach the conversation, and stop Claude there.
  it('ends with the bar on one Esc, from the field and from its button', async () => {
    const { user, field, lookFor } = await open('hello');
    await lookFor('needle');
    await screen.findByText(LOOKING);
    await user.keyboard('{Escape}');
    expect(field).not.toBeInTheDocument();
    bring(['nothing here'], 'p2');
    expect(awaited()).toBeNull();
  });

  it('keeps the keyboard as the button it was on goes', async () => {
    const { user, field, lookFor } = await open('hello');
    await lookFor('needle');
    const stop = await screen.findByRole('button', { name: '停止' });
    act(() => stop.focus());
    bring(['the beginning']);
    expect(stop).not.toBeInTheDocument();
    expect(field).toHaveFocus();
    await user.keyboard('{Escape}');
    expect(field).not.toBeInTheDocument();
  });

  it('waits for the words an input method makes of the letters', async () => {
    const { field } = await open('hello');
    fireEvent.compositionStart(field);
    fireEvent.change(field, { target: { value: 'deng ta' } });
    await act(() => new Promise((resolve) => setTimeout(resolve, 200)));
    expect(queryOf(TAB)).toBe('');
    expect(awaited()).toBeNull();
    // Esc gives up the letters, not the bar.
    fireEvent.keyDown(field, { key: 'Escape', isComposing: true });
    fireEvent.keyDown(field, { key: 'Escape', keyCode: 229 });
    expect(field).toBeInTheDocument();
    fireEvent.change(field, { target: { value: '燈塔' } });
    fireEvent.compositionEnd(field);
    await waitFor(() => expect(queryOf(TAB)).toBe('燈塔'));
    expect(awaited()).toBe('p1');
  });

  it('is not offered with more than it keeps', async () => {
    const { lookFor } = await open('needle '.repeat(2001));
    await lookFor('needle');
    expect(await screen.findByText('超過 2000 個')).toBeInTheDocument();
    expect(screen.getByText(NOT_SEARCHED)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '往前找' })).toBeNull();
  });

  it('ends with the bar', async () => {
    const { user, lookFor } = await open('hello');
    await lookFor('needle');
    await screen.findByText(LOOKING);
    await user.click(screen.getByRole('button', { name: '關閉尋找列' }));
    bring(['nothing here'], 'p2');
    expect(awaited()).toBeNull();
  });

  it('goes on from what is found already only when asked, to the next older one', async () => {
    const { user, lookFor } = await open('hello', 'a needle');
    await lookFor('needle');
    await screen.findByText('第 1 個，共 1 個');
    expect(awaited()).toBeNull();
    await user.click(screen.getByRole('button', { name: '往前找' }));
    expect(screen.getByText(LOOKING)).toBeInTheDocument();
    expect(screen.getByText('第 1 個，共 1 個')).toBeInTheDocument();
    bring(['an old needle', 'nothing here', 'a later needle'], 'p2');
    expect(screen.getByText('第 2 個，共 3 個')).toBeInTheDocument();
    expect(jumpedTo()).toBe('p1-2');
    expect(awaited()).toBeNull();
  });

  it('goes on past one said meanwhile below', async () => {
    const { user, lookFor, say } = await open('hello', 'a needle');
    await lookFor('needle');
    await screen.findByText('第 1 個，共 1 個');
    await user.click(screen.getByRole('button', { name: '往前找' }));
    say('new', 'one more needle');
    expect(await screen.findByText('第 1 個，共 2 個')).toBeInTheDocument();
    expect(screen.getByText(LOOKING)).toBeInTheDocument();
    bring(['an old needle'], 'p2');
    expect(screen.getByText('第 1 個，共 3 個')).toBeInTheDocument();
    expect(jumpedTo()).toBe('p1-0');
  });
});

describe('the rows on screen', () => {
  /** Every item 100 pixels tall, one under the other, in a view 300 pixels tall. */
  function stackItems() {
    const drawn = () => [...document.querySelectorAll('[data-item-id]')];
    const view = { top: 0 };
    const most = () => Math.max(0, drawn().length * 100 - 300);
    const spy = (name: 'clientHeight' | 'scrollHeight', value: () => number) =>
      vi.spyOn(HTMLElement.prototype, name, 'get').mockImplementation(value);
    spy('clientHeight', () => 300);
    spy('scrollHeight', () => drawn().length * 100);
    vi.spyOn(HTMLElement.prototype, 'scrollTop', 'get').mockImplementation(() => view.top);
    vi.spyOn(HTMLElement.prototype, 'scrollTop', 'set').mockImplementation((value: number) => {
      view.top = Math.min(most(), Math.max(0, value));
    });
    vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (
      this: Element,
    ) {
      const at = drawn().indexOf(this);
      const top = at < 0 ? 0 : at * 100 - view.top;
      return { top, bottom: top + (at < 0 ? 300 : 100), height: at < 0 ? 300 : 100 } as DOMRect;
    });
    return view;
  }

  it('stay where they are as pages come in, also after a scroll meanwhile', async () => {
    const view = stackItems();
    const { lookFor } = await open(...Array.from({ length: 20 }, (_, at) => `line ${at}`));
    const scroller = screen.getByRole('log').closest('.scroller') as Element;
    const scrollTo = (top: number) => {
      view.top = top;
      fireEvent.scroll(scroller);
    };
    fireEvent.wheel(scroller);
    scrollTo(1000);
    await lookFor('needle');
    await screen.findByText(LOOKING);
    scrollTo(900);
    bring(['old 1', 'old 2', 'old 3'], 'p2');
    expect(view.top).toBe(1200);
    bring(['older 1', 'older 2'], 'p3');
    expect(view.top).toBe(1400);
    expect(awaited()).toBe('p3');
  });

  it('are followed to the end all the same by whoever reads there', async () => {
    const view = stackItems();
    const { lookFor } = await open(...Array.from({ length: 20 }, (_, at) => `line ${at}`));
    expect(view.top).toBe(1700);
    await lookFor('needle');
    await screen.findByText(LOOKING);
    bring(['old 1', 'old 2', 'old 3'], 'p2');
    expect(view.top).toBe(2000);
  });
});
