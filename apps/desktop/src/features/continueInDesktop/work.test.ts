import { afterEach, describe, expect, it } from 'vitest';
import { patchChat } from '@/features/claudeChat/chatTestKit';
import type { BackgroundTask } from '@/features/claudeChat/tasks/taskModel';
import { chatKey, useRunningTasksStore } from '@/features/sidebar/useDaemonRunningTasks';
import type { DesktopRunningTask } from '@/ipc/types';
import { holdingTab, NOTHING_MORE, resetMoves, subject } from './moveTestKit';
import { workHere } from './work';

const task = (id: string, state: BackgroundTask['state']) => ({ id, state }) as BackgroundTask;
const queued = (id: string, state: 'waiting' | 'failed' = 'waiting') => ({
  id,
  text: id,
  images: [],
  state,
});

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
    const work = { kind: 'working', tasks: 2, queued: 1, button: null };
    expect(workHere(subject)).toEqual(work);
  });

  it('tells messages that go on by themselves from those that wait for the person', () => {
    const usageLimit = { window: 'five_hour', resetsAt: 1_000 };
    const tasks = [task('a', 'running')];
    const waiting = [queued('next', 'failed'), queued('then')];
    const work = { kind: 'tasks', tasks: 1, queued: 2 };
    const tab = holdingTab({ tasks, usageLimit, waiting });
    expect(workHere(subject)).toEqual({ ...work, button: 'sendNow' });
    patchChat(tab, { usageLimit: null });
    expect(workHere(subject)).toEqual({ ...work, button: 'retry' });
  });

  it('is waiting for the person before anything else', () => {
    holdingTab({
      isRunning: true,
      attention: { reason: 'question', message: '' },
    });
    expect(workHere(subject)).toEqual({ ...NOTHING_MORE, kind: 'waiting' });
  });

  it('is the background tasks that outlive the turn', () => {
    holdingTab({ tasks: [task('a', 'running')] });
    expect(workHere(subject)).toEqual({ ...NOTHING_MORE, kind: 'tasks', tasks: 1 });
  });

  it('is what the background service says it runs, with no tab open', () => {
    const running = [{ id: 'a' }, { id: 'b' }] as unknown as DesktopRunningTask[];
    useRunningTasksStore.setState({
      chats: { [chatKey(subject.instance, subject.session)]: running },
    });
    expect(workHere(subject)).toEqual({ ...NOTHING_MORE, kind: 'tasks', tasks: 2 });
  });

  it('is not what another account does', () => {
    holdingTab({ isRunning: true });
    expect(workHere({ ...subject, slot: 2 })).toBeNull();
  });
});
