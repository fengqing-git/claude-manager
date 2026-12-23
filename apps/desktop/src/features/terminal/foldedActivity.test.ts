import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { patchChat, showChat } from '@/features/claudeChat/chatTestKit';
import type { BackgroundTask } from '@/features/claudeChat/tasks/taskModel';
import { mostUrgent, useFoldedActivity } from './foldedActivity';
import { useTerminalStore } from './terminalStore';

describe('the mark a folded conversation shows for what is under it', () => {
  it('is an answer wanted first, then work going on, then news, then background tasks', () => {
    expect(mostUrgent(['unseen', 'working', null, 'waiting'])).toBe('waiting');
    expect(mostUrgent(['unseen', null, 'working'])).toBe('working');
    expect(mostUrgent(['tasks', 'unseen'])).toBe('unseen');
    expect(mostUrgent([null, 'tasks'])).toBe('tasks');
    expect(mostUrgent([null, null])).toBeNull();
  });
});

describe('the mark of the tabs folded away', () => {
  afterEach(() => {
    useTerminalStore.getState().closeAll();
    useChatStore.setState({ chats: {} });
  });

  it('tells no end of the one on screen, but the background tasks it left', () => {
    const { openTab, updateTab } = useTerminalStore.getState();
    const id = openTab(1, 'claude', '/work', { chat: true });
    updateTab(id, { phase: 'ready' });
    showChat(id, { hasUnseenEnd: true });
    const mark = renderHook(() => useFoldedActivity([id], []));
    expect(mark.result.current).toBeNull();
    act(() => patchChat(id, { tasks: [{ id: 'build', state: 'running' } as BackgroundTask] }));
    expect(mark.result.current).toBe('tasks');
    act(() => void openTab(1, 'claude', '/work', { chat: true }));
    expect(mark.result.current).toBe('unseen');
  });
});
