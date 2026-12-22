import { afterEach, describe, expect, it } from 'vitest';
import type { BackgroundTask } from '@/features/claudeChat/tasks/taskModel';
import { chatKey, useRunningTasksStore } from '@/features/sidebar/useDaemonRunningTasks';
import type { DesktopRunningTask } from '@/ipc/types';
import { holdingTab, resetMoves, subject } from './moveTestKit';
import { workHere } from './work';

const task = (id: string, state: BackgroundTask['state']) => ({ id, state }) as BackgroundTask;
const queued = (id: string) => ({ id, text: id, images: [], state: 'waiting' as const });

afterEach(() => {
  resetMoves();
  useRunningTasksStore.setState({ chats: {} });
});

describe('what a conversation still does here', () => {
  it('is nothing when it sits idle, or no tab has it', () => {
    expect(workHere(subject)).toBeNull();
    holdingTab();
    expect(workHere(subject)).toBeNull();
  });

  it('is its turn, with the tasks and the messages that go with it', () => {
    holdingTab({
      isRunning: true,
      tasks: [task('a', 'running'), task('b', 'running'), task('c', 'done')],
      waiting: [queued('next')],
    });
    expect(workHere(subject)).toEqual({ kind: 'working', tasks: 2, queued: 1 });
  });

  it('is waiting for the person before anything else', () => {
    holdingTab({
      isRunning: true,
      attention: { reason: 'question', message: '' },
    });
    expect(workHere(subject)).toEqual({ kind: 'waiting', tasks: 0, queued: 0 });
  });

  it('is the background tasks that outlive the turn', () => {
    holdingTab({ tasks: [task('a', 'running')] });
    expect(workHere(subject)).toEqual({ kind: 'tasks', tasks: 1, queued: 0 });
  });

  it('is what the background service says it runs, with no tab open', () => {
    const running = [{ id: 'a' }, { id: 'b' }] as unknown as DesktopRunningTask[];
    useRunningTasksStore.setState({
      chats: { [chatKey(subject.instance, subject.session)]: running },
    });
    expect(workHere(subject)).toEqual({ kind: 'tasks', tasks: 2, queued: 0 });
  });

  it('is not what another account does', () => {
    holdingTab({ isRunning: true });
    expect(workHere({ ...subject, slot: 2 })).toBeNull();
  });
});
