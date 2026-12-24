// To the CLI a command on the computer that it moved to the background is a call to some server, and
// the daemon names its task by the start of its first line. The call, with all of it, is still in the
// conversation.
import { useMemo } from 'react';
import type { ChatItem, ToolItem } from '../chatModel';
import { useChatStore } from '../chatStore';
import { field, shellOf } from '../runs/commandWords';
import { isOnHost, movedTo } from '../tools/hostCommand';
import type { BackgroundTask } from './taskModel';

const NO_ITEMS: readonly ChatItem[] = [];
const NO_CALLS: ReadonlyMap<string, ToolItem> = new Map();
const movedIn = new WeakMap<readonly ChatItem[], ReadonlyMap<string, ToolItem>>();

/** The commands on the computer that went on in the background, by the task each went on as. */
function movedCommands(items: readonly ChatItem[]): ReadonlyMap<string, ToolItem> {
  const known = movedIn.get(items);
  if (known) return known;
  const calls = new Map<string, ToolItem>();
  for (const item of items) {
    if (item.kind !== 'tool' || !isOnHost(item)) continue;
    const task = movedTo(item);
    if (task !== null) calls.set(task, item);
  }
  const moved = calls.size > 0 ? calls : NO_CALLS;
  movedIn.set(items, moved);
  return moved;
}

/** A task as a list tells it: such a command by the name its line has, with the whole of it. */
export function useToldTask(tabId: string, task: BackgroundTask): BackgroundTask;
export function useToldTask(
  tabId: string | null,
  task: BackgroundTask | null,
): BackgroundTask | null;
export function useToldTask(
  tabId: string | null,
  task: BackgroundTask | null,
): BackgroundTask | null {
  const cliId = task?.command === '' ? task.cliId : null;
  const call = useChatStore((state) =>
    tabId === null || cliId === null
      ? undefined
      : movedCommands(state.chats[tabId]?.items ?? NO_ITEMS).get(cliId),
  );
  return useMemo(() => {
    const ran = field(call?.input, 'command').trim();
    if (!task || !call || !ran) return task;
    const title = shellOf(call).name || task.title;
    return { ...task, kind: 'shell', title, detail: '', command: ran };
  }, [task, call]);
}
