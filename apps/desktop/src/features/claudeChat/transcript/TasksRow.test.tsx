import { screen } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { INITIAL_CHAT, type ToolItem } from '../chatModel';
import { useChatStore } from '../chatStore';
import type { BackgroundTask } from '../tasks/taskModel';
import { TasksRow } from './TasksRow';

vi.mock('../chatRoute', async (original) => ({
  ...(await original<typeof import('../chatRoute')>()),
  send: vi.fn(),
}));
vi.mock('../chatActions', async (original) => ({
  ...(await original<typeof import('../chatActions')>()),
  showChatPane: vi.fn(),
}));

const TAB = 'tab';
const server: ToolItem = {
  kind: 'tool',
  id: 'c-t1',
  tool: 'Bash',
  input: { command: 'pnpm dev', run_in_background: true },
  state: 'done',
  output: 'Command running in background with ID: b1. Output is being written to: /tmp/b1.output.',
  isTask: true,
};

function seed(tasks: readonly Partial<BackgroundTask>[]) {
  const all = tasks as readonly BackgroundTask[];
  useChatStore.setState({ chats: { [TAB]: { ...INITIAL_CHAT, phase: 'active', tasks: all } } });
}

beforeEach(() => useChatStore.setState({ chats: {} }));

describe('a call whose work lives in the tasks panel', () => {
  it('is a line that leads there while the panel lists it', async () => {
    const task = { id: 'c-t1', kind: 'shell', title: 'Serve it', state: 'running', startedAt: 1 };
    seed([{ ...task, isBackground: true } as Partial<BackgroundTask>]);
    renderWithProviders(<TasksRow tabId={TAB} tools={[server]} />);
    expect(await screen.findByRole('button', { name: /背景指令：Serve it/ })).toBeInTheDocument();
    expect(screen.queryByText(/開始執行/)).toBeNull();
  });

  it('is told like any other call when the conversation comes from its record', async () => {
    seed([]);
    renderWithProviders(<TasksRow tabId={TAB} tools={[server]} />);
    // Begun, with no mark that says it is over.
    const line = await screen.findByRole('button', { name: /^開始執行 pnpm dev$/ });
    expect(line.closest('[data-item-id]')).toHaveAttribute('data-item-id', 'c-t1');
  });

  it('waits for the panel to list one that has just started', () => {
    seed([]);
    renderWithProviders(<TasksRow tabId={TAB} tools={[{ ...server, state: 'running' }]} />);
    expect(screen.queryByRole('button')).toBeNull();
  });
});
