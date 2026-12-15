import { useSyncExternalStore } from 'react';
import type { PluginNotice } from '@/ipc/types';
import { LeavingToastQueue } from '@/ui/Toast';
import {
  MAX_BODY_CHARS,
  MAX_NAME_CHARS,
  MAX_TITLE_CHARS,
  plainLine,
  plainParagraphs,
} from './plainText';

/** A plugin's notifications shown at once; the rest only count. */
export const SHOWN_PER_PLUGIN = 3;
/** How long a plugin's toast stays after its latest notification, unless held. */
export const NOTICE_TIMEOUT = 8000;

/** What one of the region's toasts is about: a plugin, by its id in the store. */
export interface NoticeToast {
  plugin: string;
}

export interface ShownNotice {
  /** Tells notifications apart on screen. */
  key: string;
  title: string;
  body: string;
  at: string;
}

/** One plugin's notifications, on screen or waiting for the window to be in front. */
export interface NoticeGroup {
  plugin: string;
  name: string;
  /** The page a click opens; null when the plugin has none. */
  page: string | null;
  /** Newest first, at most SHOWN_PER_PLUGIN. */
  notices: ShownNotice[];
  /** How many more came than are shown. */
  more: number;
  /** When it last changed on screen: its times read from then, so they don't tick by. */
  shownAt: number;
}

/** One toast for each plugin; two at a time, so they leave room for everything else. */
export const pluginNoticeQueue = new LeavingToastQueue<NoticeToast>({ maxVisibleToasts: 2 });

let shownCount = 0;

function groupOf(notice: PluginNotice): NoticeGroup {
  shownCount += 1;
  return {
    plugin: notice.plugin,
    name: plainLine(notice.name, MAX_NAME_CHARS) || plainLine(notice.slug, MAX_NAME_CHARS),
    page: notice.page ?? null,
    notices: [
      {
        key: `notice-${shownCount}`,
        title: plainLine(notice.title, MAX_TITLE_CHARS),
        // An empty line between paragraphs would take one of the few lines a notice shows.
        body: plainParagraphs(notice.body, MAX_BODY_CHARS).replaceAll('\n\n', '\n'),
        at: notice.at,
      },
    ],
    more: 0,
    shownAt: Date.now(),
  };
}

/** `incoming`, which came later, in front of `group`. */
function merged(group: NoticeGroup | undefined, incoming: NoticeGroup): NoticeGroup {
  const notices = [...incoming.notices, ...(group?.notices ?? [])];
  return {
    ...incoming,
    notices: notices.slice(0, SHOWN_PER_PLUGIN),
    more: (group?.more ?? 0) + incoming.more + Math.max(0, notices.length - SHOWN_PER_PLUGIN),
  };
}

/** Pointing at the region (`data-plugin-notices`) or focus in it holds every toast. */
function isRegionHeld(): boolean {
  const region = document.querySelector('[data-plugin-notices]');
  return region !== null && (region.matches(':hover') || region.contains(document.activeElement));
}

function isDrawn(key: string): boolean {
  return document.querySelector(`[data-toast-key="${CSS.escape(key)}"]`) !== null;
}

/** A toast on screen gets its whole time again, from now; one held keeps waiting. */
function extend(key: string): void {
  const toast = pluginNoticeQueue.visibleToasts.find((visible) => visible.key === key);
  // One not drawn yet starts its whole time once it is.
  if (!toast?.timer || toast.timeout === undefined || !isDrawn(key)) return;
  // A reset starts a countdown without stopping the one running, so that stops first.
  toast.timer.pause();
  toast.timer.reset(toast.timeout);
  if (isRegionHeld()) toast.timer.pause();
}

class NoticeBoard {
  private onScreen = new Map<string, { key: string; group: NoticeGroup }>();
  private held = new Map<string, NoticeGroup>();
  private listeners = new Set<() => void>();

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  group(plugin: string): NoticeGroup | undefined {
    return this.onScreen.get(plugin)?.group;
  }

  /** Shows `notice` now, with the plugin's others on screen. */
  show(notice: PluginNotice): void {
    this.put(groupOf(notice));
    this.changed();
  }

  /** Keeps `notice` until the window is in front again. */
  hold(notice: PluginNotice): void {
    this.held.set(notice.plugin, merged(this.held.get(notice.plugin), groupOf(notice)));
  }

  /** Shows what was kept while the window was away. */
  release(): void {
    if (this.held.size === 0) return;
    const held = [...this.held.values()];
    this.held.clear();
    for (const group of held) this.put(group);
    this.changed();
  }

  clear(): void {
    this.onScreen.clear();
    this.held.clear();
    pluginNoticeQueue.clear();
    this.changed();
  }

  private put(incoming: NoticeGroup): void {
    const { plugin } = incoming;
    const showing = this.onScreen.get(plugin);
    if (showing) {
      showing.group = { ...merged(showing.group, incoming), shownAt: Date.now() };
      extend(showing.key);
      return;
    }
    const entry = { key: '', group: { ...merged(undefined, incoming), shownAt: Date.now() } };
    this.onScreen.set(plugin, entry);
    entry.key = pluginNoticeQueue.add(
      { plugin },
      {
        timeout: NOTICE_TIMEOUT,
        onClose: () => {
          if (this.onScreen.get(plugin) !== entry) return;
          this.onScreen.delete(plugin);
          this.changed();
        },
      },
    );
  }

  private changed(): void {
    for (const listener of this.listeners) listener();
  }
}

export const noticeBoard = new NoticeBoard();

function subscribeToQueue(listener: () => void): () => void {
  return pluginNoticeQueue.subscribe(listener);
}

/** Whether any plugin's notification is on screen. */
export function useIsShowingNotices(): boolean {
  return useSyncExternalStore(
    subscribeToQueue,
    () => pluginNoticeQueue.visibleToasts.length > 0,
    () => false,
  );
}

/** The notifications of `plugin` on screen, kept current. */
export function useNoticeGroup(plugin: string): NoticeGroup | undefined {
  return useSyncExternalStore(
    noticeBoard.subscribe,
    () => noticeBoard.group(plugin),
    () => undefined,
  );
}
