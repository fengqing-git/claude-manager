// The tasks each conversation the daemon runs on its own engine has running now, for the
// sidebar: read once per account with `chat.runningTasks`, then kept up by `chat.tasks`. What a
// tab runs on the app's engine is not here: that tab's chat holds its tasks.
import { useEffect, useMemo, useRef, useState } from 'react';
import { create } from 'zustand';
import { useConnection, useDaemon, useDaemonEvents } from '@/ipc/DaemonProvider';
import type { ChatRunningTasks, DesktopRunningTask } from '@/ipc/types';
import { type ChatTaskRef, refsKey, refsOfRunning, sessionTasksKey } from './chatTaskRows';

interface RunningTasksState {
  /** By `chatKey`: only conversations that run something. */
  chats: Readonly<Record<string, readonly DesktopRunningTask[]>>;
}

export const useRunningTasksStore = create<RunningTasksState>()(() => ({ chats: {} }));

export const chatKey = (instance: string, session: string) => `${instance}\u0000${session}`;

const NO_TASKS: readonly DesktopRunningTask[] = [];

function apply(change: ChatRunningTasks): void {
  const key = chatKey(change.chat.instance, change.chat.session);
  useRunningTasksStore.setState((state) => {
    const { [key]: _gone, ...rest } = state.chats;
    return { chats: change.tasks.length > 0 ? { ...rest, [key]: change.tasks } : rest };
  });
}

/** What a read found for `instance`, leaving alone the conversations told of since it began. */
function replace(instance: string, read: readonly ChatRunningTasks[], told: ReadonlySet<string>) {
  const prefix = `${instance}\u0000`;
  useRunningTasksStore.setState((state) => {
    const chats: Record<string, readonly DesktopRunningTask[]> = {};
    for (const [key, tasks] of Object.entries(state.chats)) {
      if (!key.startsWith(prefix) || told.has(key)) chats[key] = tasks;
    }
    for (const change of read) {
      const key = chatKey(change.chat.instance, change.chat.session);
      if (!told.has(key) && change.tasks.length > 0) chats[key] = change.tasks;
    }
    return { chats };
  });
}

/** Keeps the account's running tasks up while its sidebar shows. */
export function useDaemonRunningTasks(instance: string): void {
  const client = useDaemon();
  const isConnected = useConnection().connection === 'connected';
  const [reads, setReads] = useState(0);
  const told = useRef(new Set<string>());

  // biome-ignore lint/correctness/useExhaustiveDependencies: `reads` asks for a fresh read
  useEffect(() => {
    if (!isConnected) return;
    let isCurrent = true;
    told.current = new Set();
    client
      .call('chat.runningTasks', { instance })
      .then((read) => {
        if (isCurrent) replace(instance, read, told.current);
      })
      // An older daemon, or one that runs no conversation itself: nothing to show.
      .catch(() => {});
    return () => {
      isCurrent = false;
    };
  }, [client, instance, isConnected, reads]);

  useDaemonEvents((event) => {
    if (event.event === 'chat.tasks') {
      const change = event.data;
      if (change.chat.instance !== instance) return;
      told.current.add(chatKey(instance, change.chat.session));
      apply(change);
    } else if (event.event === 'snapshot') {
      setReads((count) => count + 1);
    }
  });
}

/** The running tasks of the conversation `session` the daemon runs, as the store has them now. */
export function useDaemonTask(
  instance: string,
  session: string | null,
  task: string,
): DesktopRunningTask | null {
  return useRunningTasksStore((state) =>
    session === null
      ? null
      : ((state.chats[chatKey(instance, session)] ?? NO_TASKS).find((each) => each.id === task) ??
        null),
  );
}

/** Which tasks each of the account's daemon-run conversations runs, by `sessionTasksKey`. */
export function useDaemonTaskRefs(instance: string): ReadonlyMap<string, readonly ChatTaskRef[]> {
  const prefix = `${instance}\u0000`;
  const key = useRunningTasksStore((state) =>
    Object.entries(state.chats)
      .filter(([chat]) => chat.startsWith(prefix))
      .map(([chat, tasks]) => `${chat}\u0001${refsKey(refsOfRunning(tasks))}`)
      .sort()
      .join('\u0002'),
  );
  // biome-ignore lint/correctness/useExhaustiveDependencies: `key` stands for the store's tasks
  return useMemo(() => {
    const refs = new Map<string, readonly ChatTaskRef[]>();
    for (const [chat, tasks] of Object.entries(useRunningTasksStore.getState().chats)) {
      if (!chat.startsWith(prefix)) continue;
      refs.set(sessionTasksKey(chat.slice(prefix.length)), refsOfRunning(tasks));
    }
    return refs;
  }, [key, prefix]);
}
