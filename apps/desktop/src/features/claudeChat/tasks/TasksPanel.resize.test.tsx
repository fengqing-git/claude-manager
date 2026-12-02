import { fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { getUiPreferences, setUiPreferences } from '@/app/uiPreferences';
import { createMockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { INITIAL_CHAT } from '../chatModel';
import { useChatStore } from '../chatStore';
import { TasksPanel } from './TasksPanel';
import { useTasksPanelStore } from './tasksPanelStore';

vi.mock('../chatRoute', async (original) => ({
  ...(await original<typeof import('../chatRoute')>()),
  send: vi.fn(),
}));
vi.mock('../chatActions', async (original) => ({
  ...(await original<typeof import('../chatActions')>()),
  showChatPane: vi.fn(),
}));

const TAB = 'tab';
const pointer = (clientX: number) => ({ pointerId: 1, button: 0, clientX });

function open(isWide = false) {
  useChatStore.setState({
    chats: { [TAB]: { ...INITIAL_CHAT, phase: 'active', pane: 'chat', tasks: [] } },
  });
  useTasksPanelStore.setState({
    tabs: { [TAB]: { isOpen: true, isWide, isFinishedOpen: false, expanded: [], focus: null } },
  });
  const connection = createMockConnection({ live: false, latency: 0 });
  return renderWithProviders(
    <div>
      <TasksPanel tabId={TAB} onClosed={() => {}} />
    </div>,
    { connection },
  );
}

beforeEach(() => {
  // Room beside the conversation: the panel lies there, not over it.
  vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(1400);
});
afterEach(() => setUiPreferences({ chatTasksWidth: null }));

describe('the background tasks panel beside a conversation', () => {
  it('widens as its left edge is dragged left, keeps the width, and resets on a double-click', async () => {
    open();
    const edge = await screen.findByRole('separator', { name: '調整背景任務面板寬度' });
    expect(edge).toHaveAttribute('aria-valuenow', '380');
    fireEvent.pointerDown(edge, pointer(900));
    fireEvent.pointerMove(edge, pointer(840));
    expect(edge.closest('[data-resizing]')).not.toBeNull();
    fireEvent.pointerUp(edge, pointer(840));
    await waitFor(() => expect(getUiPreferences().chatTasksWidth).toBe(440));
    fireEvent.doubleClick(edge);
    await waitFor(() => expect(getUiPreferences().chatTasksWidth).toBeNull());
  });

  it('has no edge while it lies over the conversation', async () => {
    open(true);
    await screen.findByRole('complementary', { name: '背景任務' });
    expect(screen.queryByRole('separator')).toBeNull();
  });
});
