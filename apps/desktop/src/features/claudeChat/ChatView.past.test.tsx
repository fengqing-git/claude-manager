import { act, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ChatView } from './ChatView';
import { useChatStore } from './chatStore';
import { createDaemonChat } from './viewer/daemonState';
import { feedViewer, putDaemonChat } from './viewer/daemonStore';
import { chatRef, DaemonLog } from './viewer/fixtures/daemonLog';
import { INITIAL_VIEW } from './viewer/viewState';

const TAB = 'tab';

async function view() {
  renderWithProviders(<ChatView tabId={TAB} folder="app" />);
  return screen.findByRole('region', { name: 'Claude 對話' });
}

beforeEach(() => {
  useChatStore.setState({ chats: {}, viewers: {} });
  putDaemonChat(
    TAB,
    createDaemonChat(chatRef(), { ...INITIAL_VIEW, phase: 'active', pane: 'chat' }),
  );
});
afterEach(() => useChatStore.setState({ chats: {}, viewers: {} }));

describe('a conversation on the daemon’s engine with a past in its record', () => {
  it('waits for its past rather than offering a fresh start', async () => {
    const chat = await view();
    act(() => {
      feedViewer(TAB, { kind: 'opened', opened: new DaemonLog().opened(200, 'hn') });
    });
    expect(within(chat).getByRole('status', { name: '正在讀取對話' })).toBeInTheDocument();
    expect(within(chat).queryByRole('heading', { name: '今天要做什麼？' })).toBeNull();
  });

  it('offers its past again when the page did not come', async () => {
    const chat = await view();
    act(() => {
      feedViewer(TAB, { kind: 'opened', opened: new DaemonLog().opened(200, 'hn') });
      feedViewer(TAB, { kind: 'earlierFailed', cursor: 'hn' });
    });
    expect(within(chat).getByRole('status')).toHaveTextContent(
      '讀不到這段對話先前的內容，但 Claude 仍記得。',
    );
    expect(within(chat).getByRole('button', { name: '顯示更早的內容' })).toBeInTheDocument();
    expect(within(chat).queryByRole('heading', { name: '今天要做什麼？' })).toBeNull();
  });

  it('opens a new conversation on its first page', async () => {
    const chat = await view();
    act(() => {
      feedViewer(TAB, { kind: 'opened', opened: new DaemonLog().opened() });
    });
    expect(within(chat).getByRole('heading', { name: '今天要做什麼？' })).toBeInTheDocument();
  });
});
