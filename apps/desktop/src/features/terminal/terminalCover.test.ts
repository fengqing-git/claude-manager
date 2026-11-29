import { renderHook } from '@testing-library/react';
import type { Terminal } from '@xterm/xterm';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import tabContentCss from './TabContent.module.css?raw';
import terminalViewCss from './TerminalView.module.css?raw';
import {
  followDrawing,
  revealTerminal,
  useTerminalCover,
  WAKE_FRAMES,
  WAKING,
} from './terminalCover';
import { type Entry, entries } from './terminalEntries';

function emitter() {
  const listeners = new Set<() => void>();
  return {
    on: (listener: () => void) => {
      listeners.add(listener);
      return { dispose: () => listeners.delete(listener) };
    },
    fire: () => {
      for (const listener of [...listeners]) listener();
    },
    get count() {
      return listeners.size;
    },
  };
}

/** A tab's terminal as the cover sees it: its element and xterm's events, followed from birth. */
function terminalFor(tabId: string) {
  const written = emitter();
  const resized = emitter();
  const drawn = emitter();
  const terminal = {
    onWriteParsed: written.on,
    onResize: resized.on,
    onRender: drawn.on,
  } as unknown as Terminal;
  const entry = { element: document.createElement('div'), terminal } as unknown as Entry;
  entries.set(tabId, entry);
  const following = followDrawing(terminal);
  return { entry, element: entry.element, written, resized, drawn, following };
}

let frames: FrameRequestCallback[] = [];
function nextFrame() {
  const due = frames;
  frames = [];
  for (const callback of due) callback(0);
}

beforeEach(() => {
  frames = [];
  vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => {
    frames.push(callback);
    return frames.length;
  });
  vi.stubGlobal('cancelAnimationFrame', () => {
    frames = [];
  });
});

afterEach(() => {
  entries.clear();
  vi.unstubAllGlobals();
});

describe('a terminal coming into view', () => {
  it('shows at once when it has drawn everything it was given', () => {
    const { entry, element, written, drawn } = terminalFor('tab-1');
    written.fire();
    drawn.fire();
    revealTerminal(entry);
    expect(element.hasAttribute(WAKING)).toBe(false);
  });

  it('stays unseen after output it has not drawn, until xterm draws it', () => {
    const { entry, element, written, drawn } = terminalFor('tab-1');
    written.fire();
    revealTerminal(entry);
    expect(element.hasAttribute(WAKING)).toBe(true);

    drawn.fire();
    expect(element.hasAttribute(WAKING)).toBe(false);
    // Only the lifelong follower listens now.
    expect(drawn.count).toBe(1);
  });

  it('waits the same way for a new size it has not drawn', () => {
    const { entry, element, resized } = terminalFor('tab-1');
    resized.fire();
    revealTerminal(entry);
    expect(element.hasAttribute(WAKING)).toBe(true);
  });

  it('shows anyway after a few frames when xterm has nothing to draw', () => {
    const { entry, element, written } = terminalFor('tab-1');
    written.fire();
    revealTerminal(entry);
    for (let frame = 1; frame < WAKE_FRAMES; frame += 1) nextFrame();
    expect(element.hasAttribute(WAKING)).toBe(true);
    nextFrame();
    expect(element.hasAttribute(WAKING)).toBe(false);
  });

  it('waits afresh when it comes into view again before its drawing', () => {
    const { entry, element, written, drawn } = terminalFor('tab-1');
    written.fire();
    revealTerminal(entry);
    nextFrame();
    revealTerminal(entry);
    expect(drawn.count).toBe(2);
    for (let frame = 1; frame < WAKE_FRAMES; frame += 1) nextFrame();
    expect(element.hasAttribute(WAKING)).toBe(true);
    drawn.fire();
    expect(element.hasAttribute(WAKING)).toBe(false);
  });

  it('is no longer followed once its terminal goes', () => {
    const { written, resized, drawn, following } = terminalFor('tab-1');
    following.dispose();
    expect([written.count, resized.count, drawn.count]).toEqual([0, 0, 0]);
  });
});

describe('useTerminalCover', () => {
  it('reveals the terminal as the chat stops covering it', () => {
    const { element, written } = terminalFor('tab-1');
    const { rerender } = renderHook(({ isCovered }) => useTerminalCover('tab-1', isCovered), {
      initialProps: { isCovered: true },
    });
    written.fire();
    expect(element.hasAttribute(WAKING)).toBe(false);
    rerender({ isCovered: false });
    expect(element.hasAttribute(WAKING)).toBe(true);
  });

  it('does nothing for a tab whose terminal is gone', () => {
    const { rerender } = renderHook(({ isCovered }) => useTerminalCover('tab-gone', isCovered), {
      initialProps: { isCovered: true },
    });
    expect(() => rerender({ isCovered: false })).not.toThrow();
  });
});

describe('the stylesheets the cover relies on', () => {
  it('skip the covered terminal content, which xterm counts as off screen', () => {
    expect(tabContentCss).toMatch(
      /\.terminalLayer\[data-covered\] > \* \{\s*content-visibility: hidden;/,
    );
  });

  it('hide a waking terminal by opacity, so it can still take the focus', () => {
    expect(terminalViewCss).toMatch(/\.cm-terminal-host\[data-waking\]\) \{\s*opacity: 0;/);
  });
});
