// Which subagents and background tasks each of an account's conversations runs now, for the
// sidebar's tree: a tab's own chat for the conversations tabs hold, the daemon's word for those it
// runs by itself. Only a task starting, ending or moving changes the answer.
import { useMemo } from 'react';
import { useChatStore } from '@/features/claudeChat/chatStore';
import type { BackgroundTask } from '@/features/claudeChat/tasks/taskModel';
import { type ChatTaskRef, refsKey, refsOfTasks, tabTasksKey } from './chatTaskRows';
import { useDaemonRunningTasks, useDaemonTaskRefs } from './useDaemonRunningTasks';

const keys = new WeakMap<readonly BackgroundTask[], string>();

/** `refsKey` of a chat's tasks, worked out once for each list. */
function keyOf(tasks: readonly BackgroundTask[] | undefined): string {
  if (!tasks) return '';
  let key = keys.get(tasks);
  if (key === undefined) {
    key = refsKey(refsOfTasks(tasks));
    keys.set(tasks, key);
  }
  return key;
}

export function useChatTaskRefs(
  instance: string,
  tabs: readonly string[],
): ReadonlyMap<string, readonly ChatTaskRef[]> {
  useDaemonRunningTasks(instance);
  const daemon = useDaemonTaskRefs(instance);
  const ofTabs = useChatStore((state) =>
    tabs.map((tab) => `${tab}\u0001${keyOf(state.chats[tab]?.tasks)}`).join('\u0002'),
  );
  // biome-ignore lint/correctness/useExhaustiveDependencies: `ofTabs` stands for the tabs' tasks
  return useMemo(() => {
    const refs = new Map(daemon);
    const { chats } = useChatStore.getState();
    for (const tab of tabs) {
      const running = refsOfTasks(chats[tab]?.tasks);
      if (running.length > 0) refs.set(tabTasksKey(tab), running);
    }
    return refs;
  }, [daemon, ofTabs]);
}
