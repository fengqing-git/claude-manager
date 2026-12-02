// A `chat.watch` of a conversation the preview's daemon runs: after a round trip the viewer is
// named, then gets the events after `after` while the log still has them in that epoch, else the
// snapshot, then the desktop frame once Claude Code said hello, and every change after that.
import type { ChatControls, ChatDesktop, ChatOpened } from '@/gen/proto';
import type { ChatWatch, ChatWatchHandlers } from '../../client';
import type { ChatRef, WatchChatParams } from '../../types';
import type { MockRuntime } from '../runtime';
import type { ChatLog, ChatWatcher, LoggedChat } from './chatLog';

export interface WatchView {
  /** The daemon's id for the viewer: the window's place. */
  viewer: string;
  /** The conversation its snapshot names: a fork's own once it was named. */
  chat(): ChatRef;
  title(): string;
  cwd(): string;
  controls(): ChatControls;
  /** Where older items start, for `chat.items`. */
  earlier(): string | undefined;
  /** The desktop frame once Claude Code said hello; null before. */
  desktop(chat: ChatRef): ChatDesktop | null;
}

/** What a viewer that opens now is given first. */
export function openedFor(
  logged: LoggedChat,
  log: ChatLog,
  view: WatchView,
  params: Pick<WatchChatParams, 'epoch' | 'after'>,
): ChatOpened {
  const after = params.epoch === logged.epoch ? params.after : undefined;
  const oldest = logged.events[0]?.seq ?? log.next(logged);
  if (after !== undefined && after !== null && after + 1 >= oldest) {
    return {
      kind: 'events',
      events: logged.events.filter((event) => event.seq > after),
      next: log.next(logged),
      hasLater: false,
    };
  }
  const earlier = view.earlier();
  return {
    kind: 'snapshot',
    chat: view.chat(),
    epoch: logged.epoch,
    next: log.next(logged),
    title: view.title(),
    cwd: view.cwd(),
    status: structuredClone(logged.status),
    controls: structuredClone(view.controls()),
    queue: structuredClone(logged.queue),
    items: structuredClone(logged.items),
    ...(earlier ? { earlier } : {}),
  };
}

export function openWatch(
  runtime: MockRuntime,
  logged: LoggedChat,
  log: ChatLog,
  params: WatchChatParams,
  handlers: ChatWatchHandlers,
  view: WatchView,
): ChatWatch {
  const watcher: ChatWatcher = { chat: params.chat, handlers };
  let isOver = false;
  const cancel = runtime.schedule(runtime.options.latency, () => {
    if (isOver) return;
    handlers.onWatching?.(view.viewer);
    const opened = openedFor(logged, log, view, params);
    if (opened.kind === 'snapshot') watcher.chat = view.chat();
    handlers.onOpened(opened);
    const frame = view.desktop(watcher.chat);
    if (frame) handlers.onDesktop?.(frame);
    logged.watchers.add(watcher);
  });
  return {
    viewer: () => view.viewer,
    close() {
      isOver = true;
      cancel();
      logged.watchers.delete(watcher);
    },
  };
}
