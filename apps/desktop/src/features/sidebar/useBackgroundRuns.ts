// The account's conversations the background service runs on its own engine, by session: one a
// phone started or a plugin opened, or one a closed tab gave back to them. A row with no tab of
// its own shows from this that it runs and what it waits for, and which came from the phone or
// from which plugin.
import { useEffect, useMemo, useRef, useState } from 'react';
import type { TabActivity } from '@/features/claudeChat/tabActivity';
import { runsConversation } from '@/features/claudeChat/viewer/daemonJoin';
import { notePhone } from '@/features/continueInDesktop/phoneSince';
import { readHostRecord } from '@/features/terminal/hostRecord';
import { isMadeForPhone } from '@/features/terminal/phoneHandBack';
import { pluginOfRecord } from '@/features/terminal/pluginHandBack';
import { useDaemon, useDaemonEvents } from '@/ipc/DaemonProvider';
import type { ChatHost, ChatListEntry, DaemonEvent, PluginActor } from '@/ipc/types';
import { sessionTasksKey } from './chatTaskRows';
import { useDaemonTaskRefs } from './useDaemonRunningTasks';

export interface BackgroundRun {
  /** What the conversation is doing, as a tab's mark says it; null while it waits for a message. */
  activity: TabActivity | null;
  /** It waits in the computer's terminal for something only the terminal can answer. */
  isAtTerminal: boolean;
  /** What it waits on there was a card nobody answered in time: it moved there by itself. */
  isExpired: boolean;
  /** A phone started it. */
  isFromPhone: boolean;
  /** The plugin that opened it, as its host names it; null for one no plugin opened. */
  fromPlugin: PluginActor | null;
}

const NO_RUNS: ReadonlyMap<string, BackgroundRun> = new Map();
/** Hosts change in bursts as a conversation starts or ends; one read after the last is enough. */
const SETTLE_MS = 250;

export function activityOf(entry: Pick<ChatListEntry, 'state' | 'isUnseen'>): TabActivity | null {
  switch (entry.state) {
    case 'needsApproval':
    case 'needsAnswer':
    case 'needsPlanReview':
      return 'waiting';
    case 'replying':
      return 'working';
    default:
      return entry.isUnseen ? 'unseen' : null;
  }
}

function isOver(entry: Pick<ChatListEntry, 'state'>): boolean {
  return entry.state === 'finished' || entry.state === 'failed';
}

function isFromPhone(host: ChatHost): boolean {
  return isMadeForPhone(host.record) || readHostRecord(host.record)?.origin === 'phone';
}

/** What the hosts and the list say, put together: every running conversation of the daemon's. */
export function backgroundRuns(
  hosts: readonly ChatHost[],
  live: readonly ChatListEntry[],
): Map<string, BackgroundRun> {
  const runs = new Map<string, BackgroundRun>();
  for (const host of hosts) {
    const session = host.chat?.session;
    if (!session || !runsConversation(host, session)) continue;
    runs.set(session, {
      activity: null,
      isAtTerminal: false,
      isExpired: false,
      isFromPhone: isFromPhone(host),
      fromPlugin: pluginOfRecord(host.record),
    });
  }
  for (const entry of live) applyEntry(runs, entry);
  return runs;
}

function applyEntry(runs: Map<string, BackgroundRun>, entry: ChatListEntry): void {
  const run = runs.get(entry.chat.session);
  if (!run) return;
  if (isOver(entry)) {
    runs.delete(entry.chat.session);
    return;
  }
  runs.set(entry.chat.session, {
    ...run,
    activity: activityOf(entry),
    isAtTerminal: entry.need?.kind === 'terminal',
    isExpired: entry.need?.kind === 'terminal' && entry.need.isExpired === true,
  });
}

/** The list says nothing of background tasks: what else has nothing to tell still runs them. */
export function withTasks(
  runs: ReadonlyMap<string, BackgroundRun>,
  tasks: ReadonlyMap<string, readonly unknown[]>,
): ReadonlyMap<string, BackgroundRun> {
  const all = new Map(runs);
  for (const [session, run] of runs) {
    const running = tasks.get(sessionTasksKey(session))?.length ?? 0;
    if (run.activity === null && running > 0) all.set(session, { ...run, activity: 'tasks' });
  }
  return all;
}

function isAbout(event: DaemonEvent, instance: string): boolean {
  if (event.event === 'chatHost.changed') return event.data.instance === instance;
  return event.event === 'chatHost.removed';
}

/** The account's conversations its background service runs itself, kept up as they change. */
export function useBackgroundRuns(instance: string): ReadonlyMap<string, BackgroundRun> {
  const client = useDaemon();
  const [runs, setRuns] = useState<ReadonlyMap<string, BackgroundRun>>(NO_RUNS);
  const reading = useRef<ReturnType<typeof setTimeout> | null>(null);
  const read = useRef<() => void>(() => {});

  useEffect(() => {
    let isGone = false;
    read.current = () => {
      if (reading.current !== null) clearTimeout(reading.current);
      reading.current = setTimeout(() => {
        reading.current = null;
        void Promise.all([
          client.call('chatHost.list', { instance }),
          client.call('chat.list', { instance, limit: 1 }).catch(() => ({ live: [] })),
        ])
          .then(([hosts, list]) => {
            if (isGone) return;
            const found = backgroundRuns(hosts, list.live);
            for (const [session, run] of found) if (run.isFromPhone) notePhone(session);
            setRuns(found);
          })
          .catch(() => {});
      }, SETTLE_MS);
    };
    read.current();
    return () => {
      isGone = true;
      if (reading.current !== null) clearTimeout(reading.current);
    };
  }, [client, instance]);

  useDaemonEvents((event) => {
    if (event.event === 'chat.listChanged') {
      const { entry } = event.data;
      if (entry.chat.instance !== instance || !runs.has(entry.chat.session)) return;
      setRuns((now) => {
        const next = new Map(now);
        applyEntry(next, entry);
        return next;
      });
    } else if (event.event === 'snapshot' || isAbout(event, instance)) {
      read.current();
    }
  });

  const tasks = useDaemonTaskRefs(instance);
  return useMemo(() => withTasks(runs, tasks), [runs, tasks]);
}
