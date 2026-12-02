import { fireEvent, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { INITIAL_CHAT } from '../chatModel';
import { useChatStore } from '../chatStore';
import { useHistoryStore } from '../history/historyStore';
import { TasksButton } from './TasksButton';
import type { BackgroundTask } from './taskModel';
import { useTasksPanelStore } from './tasksPanelStore';

vi.mock('../chatRoute', async (original) => ({
  ...(await original<typeof import('../chatRoute')>()),
  send: vi.fn(),
}));
vi.mock('../chatActions', async (original) => ({
  ...(await original<typeof import('../chatActions')>()),
  showChatPane: vi.fn(),
}));
vi.mock('../kit/isShown', () => ({ isShown: () => true }));

const TAB = 'tab';

function seed(states: readonly BackgroundTask['state'][], phase: 'active' | 'starting' = 'active') {
  const tasks = states.map((state, index) => ({ id: String(index), state }) as BackgroundTask);
  useChatStore.setState({
    chats: { [TAB]: { ...INITIAL_CHAT, phase, pane: 'chat', tasks } },
  });
}

beforeEach(() => {
  useTasksPanelStore.setState({ tabs: {} });
  useHistoryStore.setState({ tabs: {} });
});

describe('TasksButton', () => {
  it('stays away until the chat is up', () => {
    seed([], 'starting');
    renderWithProviders(<TasksButton tabId={TAB} />);
    expect(screen.queryByRole('button', { name: /背景任務/ })).not.toBeInTheDocument();
  });

  it('says how many are running, in words as well as on the button', async () => {
    seed(['running', 'running', 'done']);
    renderWithProviders(<TasksButton tabId={TAB} />);
    const button = await screen.findByRole('button', { name: '背景任務，2 個進行中' });
    expect(button).toHaveTextContent('2');
  });

  it('counts nothing when nothing runs', async () => {
    seed(['done']);
    renderWithProviders(<TasksButton tabId={TAB} />);
    expect(await screen.findByRole('button', { name: '背景任務' })).not.toHaveTextContent('1');
  });

  it('opens and closes the panel, also from the keyboard', async () => {
    seed([]);
    const { user } = renderWithProviders(<TasksButton tabId={TAB} />);
    await user.click(await screen.findByRole('button', { name: '背景任務' }));
    expect(useTasksPanelStore.getState().tabs[TAB]?.isOpen).toBe(true);
    fireEvent.keyDown(window, { code: 'KeyB', ctrlKey: true, shiftKey: true });
    expect(useTasksPanelStore.getState().tabs[TAB]?.isOpen).toBe(false);
  });
});
