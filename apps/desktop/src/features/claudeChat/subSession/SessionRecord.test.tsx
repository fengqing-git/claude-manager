// What a start card the daemon answered leaves in the conversation, read from the card alone: the
// row as the projection makes it from the contract's card, drawn as the transcript draws it.
import { act, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { CardAsk, CardState, ItemBody } from '@/gen/proto';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { ChatItem } from '../chatModel';
import { RowView } from '../transcript/RowView';
import { applyViewerInput } from '../viewer/chatViewer';
import { projectDaemonChat } from '../viewer/daemonProjection';
import { createDaemonChat } from '../viewer/daemonState';
import { chatRef, DaemonLog } from '../viewer/fixtures/daemonLog';
import { WORDS } from '../viewer/fixtures/desktopFrame';
import { activateView, INITIAL_VIEW } from '../viewer/viewState';
import { SessionRecord } from './SessionRecord';
import { REPORT_HEAD } from './subSessionModel';
import { noteAdopting, useSubSessionStore } from './subSessionStore';

const SESSION = '7c9e6679-7425-40de-944b-e07fc1f90ae7';
const ASK = { kind: 'subSession', title: 'Docs', prompt: 'Write the docs.' } as const;

/** The row the daemon's item reads as in the conversation. */
function rowOf(body: ItemBody): ChatItem {
  const log = new DaemonLog();
  log.add('request-r1', body);
  const state = createDaemonChat(chatRef(), activateView(INITIAL_VIEW));
  const viewer = applyViewerInput(state.viewer, { kind: 'opened', opened: log.opened() }).viewer;
  const [row] = projectDaemonChat({ ...state, viewer }, WORDS).items;
  if (!row) throw new Error('no row');
  return row;
}

function answered(ask: Partial<Extract<CardAsk, { kind: 'subSession' }>>, isStarted: boolean) {
  const state: CardState = {
    state: 'answered',
    answer: { kind: 'subSession', isStarted },
    by: 'unknown',
    at: '2026-12-05T00:00:00Z',
  };
  return rowOf({ kind: 'card', ask: { ...ASK, ...ask }, state });
}

function draw(tabId: string, row: ChatItem) {
  return renderWithProviders(
    <RowView
      tabId={tabId}
      row={row}
      isStreaming={false}
      openLink={vi.fn()}
      openPath={vi.fn()}
      copy={vi.fn()}
      onShowTerminal={vi.fn()}
    />,
  );
}

const terminal = () => useTerminalStore.getState();
let parent = '';

beforeEach(() => {
  parent = terminal().openTab(1, 'claude', '/Users/me/app', { chat: true });
});

afterEach(() => {
  terminal().closeAll();
  useSubSessionStore.setState({ links: {}, titles: {}, adopting: {} });
});

describe('the line a start card leaves', () => {
  it('names one that started and opens its tab, found by its session, till the tab closes', async () => {
    const child = terminal().openTab(1, 'claude', '/Users/me/app', {
      chat: true,
      parent,
      isBackground: true,
      resume: SESSION,
    });
    const { user } = draw(parent, answered({ session: SESSION }, true));
    expect(await screen.findByText(/已開始子對話/)).toHaveTextContent('Docs');
    await user.click(screen.getByRole('button', { name: '開啟子對話 Docs' }));
    expect(terminal().active[1]).toBe(child);
    act(() => terminal().closeTab(child));
    expect(await screen.findByText('已關閉')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '開啟子對話 Docs' })).toBeNull();
  });

  it('says nothing of the tab while it is being opened', async () => {
    noteAdopting(SESSION, true);
    draw(parent, answered({ session: SESSION }, true));
    expect(await screen.findByText(/已開始子對話/)).toBeInTheDocument();
    expect(screen.queryByText('已關閉')).toBeNull();
    act(() => noteAdopting(SESSION, false));
    expect(await screen.findByText('已關閉')).toBeInTheDocument();
  });

  it('says why one could not start, Start pressed or not, and that one was skipped', async () => {
    const { unmount } = draw(parent, answered({ refusal: 'limit' }, true));
    expect(await screen.findByText(/無法開始子對話/)).toHaveTextContent(
      '這段對話開著的子對話已達上限',
    );
    unmount();
    const newer = draw(parent, answered({ refusal: 'unknown' }, false));
    expect(await screen.findByText(/無法開始子對話/)).not.toHaveTextContent('·');
    newer.unmount();
    const full = draw(parent, answered({ refusal: 'chatLimit', limit: 32 }, true));
    expect(await screen.findByText(/無法開始子對話/)).toHaveTextContent(
      '同時進行的對話已達上限：最多 32 個，已經結束的不算在內。關掉幾個不再需要、還在進行的對話分頁，就能開新的。',
    );
    full.unmount();
    draw(parent, answered({}, false));
    expect(await screen.findByText(/已略過子對話/)).toHaveTextContent('Docs');
  });

  it('leaves no line while it waits, nor once the turn stopped', () => {
    for (const state of [{ state: 'pending' }, { state: 'cancelled' }] as const) {
      const row = rowOf({ kind: 'card', ask: ASK, state });
      if (row.kind !== 'request') throw new Error('not a card');
      const { container, unmount } = renderWithProviders(
        <SessionRecord tabId={parent} item={row} />,
      );
      expect(container).toBeEmptyDOMElement();
      unmount();
    }
  });
});

describe('a report the daemon passes on', () => {
  it('reads as a report, not as the person’s words, with a way to the sub-session it names', async () => {
    const child = terminal().openTab(1, 'claude', '/Users/me/app', {
      chat: true,
      parent,
      isBackground: true,
      resume: SESSION,
    });
    const text = `${REPORT_HEAD}\n\n"Docs" (id ${SESSION}) finished a turn. Its last reply:\n> Done.`;
    const row = rowOf({ kind: 'user', text, images: [], fromQueue: false, isReport: true });
    expect(row).toMatchObject({ kind: 'user', isReport: true });
    const { user } = draw(parent, row);
    expect(await screen.findByText('子對話回報')).toBeInTheDocument();
    expect(screen.getByText(/Its last reply/)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: /^開啟/ }));
    expect(terminal().active[1]).toBe(child);
  });
});
