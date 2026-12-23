// Following the end stops on the person's own scroll alone: never because the view got shorter
// (a strip under the header, the box growing, a resize) or what it holds grew.
import { act, cleanup, fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ChatTranscript } from './ChatTranscript';
import { type ChatItem, INITIAL_CHAT } from './chatModel';
import { useChatStore } from './chatStore';
import { addItems } from './chatTestKit';
import { openChatFind, searchChat, useFindStore } from './find/findStore';
import { noteRecordChange } from './hosting/recordSignals';
import { longChatItems } from './transcript/fixtures/longChat';
import { keepPlace } from './transcript/readingPlace';
import { createDaemonChat } from './viewer/daemonState';

const TAB = 'tab';
const READ: ChatItem = {
  kind: 'tool',
  id: 'read-1',
  tool: 'Read',
  input: { file_path: '/w/a.rs' },
  state: 'done',
  output: '',
};
const REFUSED_PLAN: ChatItem = {
  kind: 'request',
  id: 'plan',
  request: 'plan',
  tool: 'ExitPlanMode',
  input: { plan: 'Step one' },
  canRemember: false,
  state: 'denied',
  summary: '',
  suggestions: [],
};
const view = { height: 600, width: 400, content: 4000, top: 0 };
const observers = new Set<() => void>();

class FakeResizeObserver {
  private readonly run: () => void;
  constructor(callback: ResizeObserverCallback) {
    this.run = () => callback([], this as unknown as ResizeObserver);
    observers.add(this.run);
  }
  observe() {}
  unobserve() {}
  disconnect() {
    observers.delete(this.run);
  }
}

const most = () => Math.max(0, view.content - view.height);

beforeEach(() => {
  Object.assign(view, { height: 600, width: 400, content: 4000, top: 0 });
  vi.stubGlobal('ResizeObserver', FakeResizeObserver);
  const spy = (name: 'clientHeight' | 'clientWidth' | 'scrollHeight', value: () => number) =>
    vi.spyOn(HTMLElement.prototype, name, 'get').mockImplementation(value);
  spy('clientHeight', () => view.height);
  spy('clientWidth', () => view.width);
  spy('scrollHeight', () => view.content);
  vi.spyOn(HTMLElement.prototype, 'scrollTop', 'get').mockImplementation(() => view.top);
  vi.spyOn(HTMLElement.prototype, 'scrollTop', 'set').mockImplementation((value: number) => {
    view.top = Math.min(most(), Math.max(0, value));
  });
});

afterEach(() => {
  observers.clear();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  useChatStore.setState({ chats: {}, viewers: {} });
  useFindStore.setState({ finds: {} });
});

async function show(isRunning = false): Promise<Element> {
  renderWithProviders(
    <ChatTranscript
      tabId={TAB}
      isRunning={isRunning}
      isAwaiting={false}
      onShowTerminal={() => {}}
    />,
  );
  const scroller = (await screen.findByRole('log')).closest('.scroller');
  if (!scroller) throw new Error('no scroller');
  return scroller;
}

async function open(isRunning = false): Promise<Element> {
  useChatStore.setState({
    chats: { [TAB]: { ...INITIAL_CHAT, phase: 'active', pane: 'chat', items: longChatItems(40) } },
  });
  const scroller = await show(isRunning);
  expect(view.top).toBe(most());
  return scroller;
}

/** Off the screen, for another tab or the terminal; what is drawn next starts at its top. */
function leave(): void {
  cleanup();
  view.top = 0;
}

/** Every item 100 pixels tall, one under the other. */
function stackItems(): void {
  vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
    const at = [...document.querySelectorAll('[data-item-id]')].indexOf(this);
    const top = at < 0 ? 0 : at * 100 - view.top;
    return { top, bottom: top + (at < 0 ? view.height : 100) } as DOMRect;
  });
}

/** The engine lays it out anew: a scroll event may come before the observers hear of it. */
function layOut(scroller: Element, change: Partial<typeof view>): void {
  Object.assign(view, change);
  view.top = Math.min(view.top, most());
  fireEvent.scroll(scroller);
  act(() => {
    for (const run of observers) run();
  });
}

/** More comes in below. */
function add(scroller: Element, ...items: ChatItem[]): void {
  act(() => addItems(TAB, ...items));
  view.content += 200;
  layOut(scroller, {});
}

const jump = () => screen.queryByRole('button', { name: /^跳到最新/ });

describe('following the end', () => {
  it.each([
    ['the view gets shorter', { height: 500 }],
    ['the view gets taller', { height: 800 }],
    ['the view gets narrower and the rows wrap anew', { width: 300, content: 5200, top: 2600 }],
    ['the content grows', { content: 4600 }],
    ['the content shrinks', { content: 3000 }],
    ['the content grows while the view gets shorter', { content: 4400, height: 540 }],
    ['a row above shrank and what is in sight was kept in place', { content: 3900, top: 3250 }],
  ])('goes on when %s', async (_, change) => {
    const scroller = await open();
    layOut(scroller, change);
    expect(view.top).toBe(most());
    expect(jump()).toBeNull();
  });

  it('goes on through a click in the conversation as the view gets shorter', async () => {
    const scroller = await open();
    fireEvent.pointerDown(scroller);
    fireEvent.pointerUp(window);
    layOut(scroller, { height: 480 });
    expect(view.top).toBe(most());
    expect(jump()).toBeNull();
  });

  it('stops once the person scrolls up, also while it grows', async () => {
    const scroller = await open();
    view.top -= 300;
    fireEvent.scroll(scroller);
    expect(jump()).not.toBeNull();
    const at = view.top;
    layOut(scroller, { content: 4600 });
    expect(view.top).toBe(at);
    fireEvent.click(jump() as HTMLElement);
    expect(view.top).toBe(most());
    expect(jump()).toBeNull();

    fireEvent.wheel(scroller);
    layOut(scroller, { content: 4900, top: view.top - 300 });
    expect(jump()).not.toBeNull();
  });

  it.each([1, 5, 20])('stops on a scroll up as short as %i pixels at a time', async (step) => {
    const scroller = await open();
    for (let scrolled = 0; scrolled < 20; scrolled += step) {
      fireEvent.wheel(scroller);
      view.top -= step;
      fireEvent.scroll(scroller);
    }
    const at = most() - 20;
    expect(view.top).toBe(at);
    // The way back shows only once the end is out of sight.
    expect(jump()).toBeNull();
    layOut(scroller, { content: 4020 });
    expect(view.top).toBe(at);
    expect(jump()).toBeNull();
    layOut(scroller, { content: 4200 });
    expect(view.top).toBe(at);
    expect(jump()).not.toBeNull();
  });

  it('keeps a scroll up the browser has not told of when more comes in', async () => {
    const scroller = await open();
    fireEvent.wheel(scroller);
    view.top -= 20;
    const at = view.top;
    view.content = 4100;
    act(() => addItems(TAB, { kind: 'assistant', id: 'more', text: 'More.' }));
    expect(view.top).toBe(at);
  });

  it('starts again only on a scroll back down near the end', async () => {
    const scroller = await open();
    view.top -= 30;
    fireEvent.scroll(scroller);
    view.top -= 5;
    fireEvent.scroll(scroller);
    layOut(scroller, { content: 4010 });
    expect(view.top).toBe(3365);
    view.top += 5;
    fireEvent.scroll(scroller);
    layOut(scroller, { content: 4300 });
    expect(view.top).toBe(most());
    expect(jump()).toBeNull();
  });

  it('goes on when a row the person closed leaves the content shorter', async () => {
    const scroller = await open();
    fireEvent.pointerDown(scroller);
    fireEvent.pointerUp(window);
    layOut(scroller, { content: 3500 });
    layOut(scroller, { content: 3900 });
    expect(view.top).toBe(most());
    expect(jump()).toBeNull();
  });

  it('goes to the end for a message sent from here, and follows on', async () => {
    const scroller = await open();
    view.top = 100;
    fireEvent.scroll(scroller);
    expect(jump()).not.toBeNull();
    // Typing is noted too, and another tab's message is not this one's.
    act(() => {
      noteRecordChange(TAB);
      noteRecordChange('other', true);
    });
    expect(view.top).toBe(100);
    act(() => noteRecordChange(TAB, true));
    expect(view.top).toBe(most());
    expect(jump()).toBeNull();
    layOut(scroller, { content: 4600 });
    expect(view.top).toBe(most());
  });

  it('stays where the person reads when a message comes from elsewhere', async () => {
    const scroller = await open();
    view.top = 100;
    fireEvent.scroll(scroller);
    view.content = 4200;
    act(() => addItems(TAB, { kind: 'user', id: 'from-phone', text: 'Go on.', images: [] }));
    layOut(scroller, {});
    expect(view.top).toBe(100);
    expect(jump()).not.toBeNull();
  });

  it('leaves a row the person opens where it is, also while it grows', async () => {
    const scroller = await open();
    const at = view.top;
    const row = scroller.querySelector('[data-item-id] button[aria-expanded="false"]');
    if (!row) throw new Error('no row to open');
    fireEvent.click(row);
    expect(row).toHaveAttribute('aria-expanded', 'true');
    view.content = 4900;
    act(() => addItems(TAB, { kind: 'assistant', id: 'more', text: 'More.' }));
    layOut(scroller, { content: 5000 });
    expect(view.top).toBe(at);
    fireEvent.click(jump() as HTMLElement);
    layOut(scroller, { content: 5200 });
    expect(view.top).toBe(most());
  });

  it('goes on as it grows after a press that opens nothing', async () => {
    const scroller = await open();
    const [copy] = screen.getAllByRole('button', { name: '複製' });
    fireEvent.click(copy as HTMLElement);
    layOut(scroller, { content: 4600 });
    expect(view.top).toBe(most());
    expect(jump()).toBeNull();
  });

  it('opens again where the person was reading, or at the end', async () => {
    stackItems();
    const scroller = await open();
    view.top = 730;
    fireEvent.scroll(scroller);
    leave();
    await show();
    expect(view.top).toBe(730);
    expect(jump()).not.toBeNull();

    fireEvent.click(jump() as HTMLElement);
    leave();
    await show();
    expect(view.top).toBe(most());
    expect(jump()).toBeNull();
  });

  it('opens at the start of a row that is shorter than what was read of it', async () => {
    stackItems();
    const scroller = await open();
    const item = scroller.querySelectorAll('[data-item-id]')[7]?.getAttribute('data-item-id');
    leave();
    // Left in the middle of a long output, open then and folded now.
    keepPlace(TAB, {
      item: item?.split(' ')[0] ?? '',
      offset: -400,
      rowLimit: 40,
      seen: null,
      answered: new Set(),
    });
    await show();
    expect(view.top).toBe(700);
  });

  it('counts what Claude said and its cards below, not the tools it used, until the end is seen', async () => {
    stackItems();
    const scroller = await open();
    view.top = 730;
    fireEvent.scroll(scroller);
    expect(jump()).toHaveAccessibleName('跳到最新');
    add(scroller, READ, { ...READ, id: 'read-2' });
    expect(jump()).toHaveAccessibleName('跳到最新');
    add(scroller, { kind: 'assistant', id: 'more', text: 'More.' }, { ...READ, id: 'read-3' });
    expect(jump()).toHaveAccessibleName('跳到最新 1 則新的');
    add(scroller, REFUSED_PLAN, { kind: 'assistant', id: 'last', text: 'Done.' });
    expect(jump()).toHaveAccessibleName('跳到最新 3 則新的');

    // Another tab for a while: what was new still is.
    leave();
    await show();
    expect(jump()).toHaveAccessibleName('跳到最新 3 則新的');
    fireEvent.click(jump() as HTMLElement);
    expect(jump()).toBeNull();
    view.top = 100;
    fireEvent.scroll(screen.getByRole('log').closest('.scroller') as Element);
    expect(jump()).toHaveAccessibleName('跳到最新');
  });

  it('counts nothing once the very end was seen, with a find open too', async () => {
    const scroller = await open(true);
    act(() => openChatFind(TAB));
    act(() => searchChat(TAB, 'expires'));
    await waitFor(() => expect(useFindStore.getState().finds[TAB]?.revealed).toBeTruthy());
    view.top = 100;
    fireEvent.scroll(scroller);
    add(scroller, { kind: 'assistant', id: 'more', text: 'More.' });
    expect(jump()).toHaveAccessibleName('跳到最新 1 則新的');
    view.top = most();
    fireEvent.scroll(scroller);
    // What comes next is not followed while it is open: the way back stays, and says only that.
    expect(jump()).toHaveAccessibleName('跳到最新');
    add(scroller, { kind: 'assistant', id: 'last', text: 'Done.' });
    expect(jump()).toHaveAccessibleName('跳到最新 1 則新的');
  });

  it('counts no card the person answered in this window, also after another tab', async () => {
    stackItems();
    const scroller = await open();
    view.top = 730;
    fireEvent.scroll(scroller);
    const chat = createDaemonChat({ instance: 'account', session: 'session' });
    const answering = { plan: { state: 'denied', summary: '' } } as const;
    act(() => useChatStore.setState({ viewers: { [TAB]: { ...chat, answering } } }));
    act(() => useChatStore.setState({ viewers: { [TAB]: chat } }));
    add(scroller, REFUSED_PLAN);
    expect(jump()).toHaveAccessibleName('跳到最新');
    leave();
    const again = await show();
    expect(jump()).toHaveAccessibleName('跳到最新');
    add(again, { ...REFUSED_PLAN, id: 'answered-on-the-phone' });
    expect(jump()).toHaveAccessibleName('跳到最新 1 則新的');
  });

  it('starts again at the end', async () => {
    const scroller = await open();
    view.top = 100;
    fireEvent.scroll(scroller);
    expect(jump()).not.toBeNull();
    view.top = most();
    fireEvent.scroll(scroller);
    expect(jump()).toBeNull();
    layOut(scroller, { height: 480 });
    expect(view.top).toBe(most());
  });
});
