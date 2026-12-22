import { afterEach, describe, expect, it, vi } from 'vitest';
import { closeOtherTabs, closeTab, closeTabs } from './tabActions';
import { useTerminalStore } from './terminalStore';

vi.mock('./terminalRegistry', () => ({ disposeTerminal: vi.fn() }));

const APP = '/work/app';
const SITE = '/work/site';
const store = () => useTerminalStore.getState();
const open = (cwd: string, options: { parent?: string; isBackground?: boolean } = {}) =>
  store().openTab(1, 'claude', cwd, { chat: true, ...options });
const look = (id: string) => store().activateTab(1, id);
const shown = () => store().active[1];

/** Every tab that comes on screen while `act` runs. */
function screens(act: () => void): (string | null | undefined)[] {
  const seen: (string | null | undefined)[] = [];
  const stop = useTerminalStore.subscribe((state, previous) => {
    if (state.active[1] !== previous.active[1]) seen.push(state.active[1]);
  });
  act();
  stop();
  return seen;
}

afterEach(() => store().closeAll());

describe('closing the conversation on screen', () => {
  it('goes back to the one looked at before, in whatever folder', () => {
    const readme = open(APP);
    open(APP);
    const post = open(SITE);
    look(readme);
    look(post);
    closeTab(post);
    expect(shown()).toBe(readme);
  });

  it('goes back after a look at one opened from the list, past those never looked at', () => {
    const [first, second, third] = [open(APP), open(APP), open(SITE)];
    look(first);
    look(second);
    // Opened out of sight, as many at once are: next in the list, but nobody looked at it.
    const unseen = open(APP, { isBackground: true });
    const glanced = open(SITE);
    closeTab(glanced);
    expect(shown()).toBe(second);
    closeTab(second);
    expect(shown()).toBe(first);
    closeTab(first);
    expect(shown()).toBe(third);
    closeTab(third);
    expect(shown()).toBe(unseen);
  });

  it('goes to the next in the list when no other was looked at', () => {
    // As the app comes back: the tabs are there, and only one has been on screen.
    const ids = [open(APP), open(APP), open(SITE), open(SITE)] as const;
    const tabs = ids.flatMap((id) => store().tabs[id] ?? []);
    store().closeAll();
    store().restoreTabs(1, tabs, { active: ids[1], collapsed: [] });
    closeTab(ids[1]);
    expect(shown()).toBe(ids[2]);
  });

  it('leaves a sub-session for the conversation it was opened from', () => {
    const parent = open(APP);
    const other = open(APP);
    look(parent);
    const child = open(APP, { parent });
    expect(store().order[1]).toEqual([parent, child, other]);
    closeTab(child);
    expect(shown()).toBe(parent);
  });

  it('stays where it is when another is closed', () => {
    const [first, second] = [open(APP), open(SITE)];
    closeTab(first);
    expect(shown()).toBe(second);
  });
});

describe('closing several at once', () => {
  it('moves the screen once, to the one looked at last of those that stay', () => {
    const [stays, a, b, c] = [open(SITE), open(APP), open(APP), open(APP)];
    for (const id of [stays, a, b, c]) look(id);
    expect(screens(() => closeTabs([a, b, c]))).toEqual([stays]);
    expect(store().order[1]).toEqual([stays]);
  });

  it('goes to one that is about to close too only when nothing else is left', () => {
    const [stays, asked, last] = [open(SITE), open(APP), open(APP)];
    for (const id of [stays, asked, last]) look(id);
    expect(screens(() => closeTabs([last], [last, asked]))).toEqual([stays]);
    closeTabs([stays], [asked]);
    expect(shown()).toBe(asked);
  });

  it('goes to the one kept when the others close, and to nothing when all do', () => {
    const [kept, a, b] = [open(APP), open(APP), open(SITE)];
    look(a);
    look(b);
    expect(screens(() => closeOtherTabs(1, kept))).toEqual([kept]);
    closeTabs([kept]);
    expect(shown()).toBeNull();
  });
});
