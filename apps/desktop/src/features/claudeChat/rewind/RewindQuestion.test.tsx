import { screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { Provider } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { showChat } from '../chatTestKit';
import type { BackgroundTask } from '../tasks/taskModel';
import { RewindQuestion } from './RewindQuestion';

vi.mock('@/features/terminal/terminalRegistry', () => ({}));

const TASK = { id: 't1', kind: 'shell', state: 'running' } as BackgroundTask;

afterEach(() => useTerminalStore.getState().closeAll());

async function ask(provider: Provider) {
  const tabId = useTerminalStore.getState().openTab(1, 'claude', '/work', { chat: true, provider });
  showChat(tabId, { tasks: [TASK] });
  renderWithProviders(
    <RewindQuestion tabId={tabId} isOpen onOpenChange={() => {}} onConfirm={() => {}} />,
  );
  return (await screen.findByRole('alertdialog')).textContent;
}

describe('what is asked before going back while something runs in the background', () => {
  it.each([
    ['claude', 'Claude 會重新啟動，進行中的 1 個背景任務會停止。'],
    ['antigravity', 'Antigravity 會重新啟動，進行中的 1 個背景任務會停止。'],
    ['codex', '進行中的 1 個背景任務會停止。'],
  ] as const)('names whose program starts again: %s', async (provider, words) => {
    expect(await ask(provider)).toContain(words);
  });
});
