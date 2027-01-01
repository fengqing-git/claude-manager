// Which of the account's other conversations with the same agent keep their programs, for one that
// waits for a place among them: those that wait for the person, those that left something running
// and those at work. 協作's take places too, and are in no list.
import { useEffect, useRef, useState } from 'react';
import { activityOf } from '@/features/sidebar/useBackgroundRuns';
import { useDaemon, useDaemonEvents } from '@/ipc/DaemonProvider';
import type { ChatListEntry, ChatRef, ChatRunningTasks, DaemonEvent } from '@/ipc/types';
import { useChatStore } from '../chatStore';
import { providerOf, type SaidProvider } from '../provider';
import type { TabActivity } from '../tabActivity';
import { useTabProvider } from '../tabProvider';

export interface PlaceHolder {
  chat: ChatRef;
  title: string;
  activity: Exclude<TabActivity, 'unseen'>;
}

/** What the person can do something about comes first. */
const ORDER: readonly PlaceHolder['activity'][] = ['waiting', 'tasks', 'working'];
const NONE: readonly PlaceHolder[] = [];
/** Conversations at work tell of every step: they are read again no more often than this. */
const SETTLE_MS = 1000;

export function placeHolders(
  own: Pick<ChatRef, 'session'>,
  provider: SaidProvider,
  live: readonly ChatListEntry[],
  running: readonly ChatRunningTasks[],
): readonly PlaceHolder[] {
  const withTasks = new Set(running.filter((one) => one.tasks.length > 0).map(keyOf));
  const holders = live.flatMap((entry): PlaceHolder[] => {
    const isOther = entry.chat.session !== own.session;
    if (!isOther || providerOf(entry.provider) !== providerOf(provider)) return [];
    const said = activityOf(entry);
    const isAtIt = said === 'waiting' || said === 'working';
    const activity = isAtIt ? said : withTasks.has(keyOf(entry)) ? 'tasks' : null;
    return activity ? [{ chat: entry.chat, title: entry.title, activity }] : [];
  });
  return holders.sort((a, b) => ORDER.indexOf(a.activity) - ORDER.indexOf(b.activity));
}

const keyOf = ({ chat }: { chat: ChatRef }) => chat.session;

function isAbout(event: DaemonEvent, instance: string): boolean {
  if (event.event === 'chat.listChanged') return event.data.entry.chat.instance === instance;
  if (event.event === 'chat.tasks') return event.data.chat.instance === instance;
  return event.event === 'snapshot';
}

/** Those the tab's conversation waits for, kept up as they change. */
export function usePlaceHolders(tabId: string): readonly PlaceHolder[] {
  const client = useDaemon();
  const provider = useTabProvider(tabId);
  const instance = useChatStore((state) => state.viewers[tabId]?.viewer.chat.instance);
  const session = useChatStore((state) => state.viewers[tabId]?.viewer.chat.session);
  const [holders, setHolders] = useState(NONE);
  const readSoon = useRef(() => {});

  useEffect(() => {
    if (instance === undefined || session === undefined) return;
    let timer: ReturnType<typeof setTimeout> | null = null;
    let isGone = false;
    const read = async () => {
      const [{ live }, running] = await Promise.all([
        client.call('chat.list', { instance, limit: 1 }),
        client.call('chat.runningTasks', { instance }),
      ]);
      if (!isGone) setHolders(placeHolders({ session }, provider, live, running));
    };
    readSoon.current = () => {
      timer ??= setTimeout(() => {
        timer = null;
        read().catch(() => {});
      }, SETTLE_MS);
    };
    read().catch(() => {});
    return () => {
      isGone = true;
      if (timer !== null) clearTimeout(timer);
      readSoon.current = () => {};
    };
  }, [client, provider, instance, session]);

  useDaemonEvents((event) => {
    if (instance !== undefined && isAbout(event, instance)) readSoon.current();
  });
  return holders;
}
