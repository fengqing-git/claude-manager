// Following the end stops on the person's own scroll alone: never because the view got shorter
// (a strip under the header, the box growing, a resize) or what it holds grew.
import { act, fireEvent, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ChatTranscript } from './ChatTranscript';
import { INITIAL_CHAT } from './chatModel';
import { useChatStore } from './chatStore';
import { longChatItems } from './transcript/fixtures/longChat';

const TAB = 'tab';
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
  useChatStore.setState({ chats: {} });
});

async function open(): Promise<Element> {
  useChatStore.setState({
    chats: { [TAB]: { ...INITIAL_CHAT, phase: 'active', pane: 'chat', items: longChatItems(40) } },
  });
  renderWithProviders(
    <ChatTranscript tabId={TAB} isRunning={false} isAwaiting={false} onShowTerminal={() => {}} />,
  );
  const scroller = (await screen.findByRole('log')).closest('.scroller');
  if (!scroller) throw new Error('no scroller');
  expect(view.top).toBe(most());
  return scroller;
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

const jump = () => screen.queryByRole('button', { name: '跳到最新' });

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
