import { Channel } from '@tauri-apps/api/core';
import type { ChatWatch, ChatWatchHandlers } from '../client';
import { toApiError } from '../errors';
import type { ApiError, WatchChatParams } from '../types';
import { type ChatWatchMessage, shell } from './shell';

/**
 * A conversation watched through the shell, from one place of this window. Every message is
 * acknowledged once its handler returned, those handled meanwhile together, so the shell
 * holds reading back while the window is behind. Messages that arrive before the shell named
 * the stream's handle are acknowledged once it has.
 */
export function watchChat(params: WatchChatParams, handlers: ChatWatchHandlers): ChatWatch {
  let handle: number | null = null;
  let viewer: string | null = null;
  let isOver = false;
  let handled = 0;
  let isAcknowledging = false;

  const acknowledge = async () => {
    if (isAcknowledging || handle === null) return;
    isAcknowledging = true;
    try {
      while (handled > 0 && !isOver) {
        const messages = handled;
        handled = 0;
        await shell.chatWatchAck(handle, messages);
      }
    } catch {
      // The watch ended; its last message says why.
    } finally {
      isAcknowledging = false;
    }
  };

  const end = (error: ApiError) => {
    if (isOver) return;
    isOver = true;
    handlers.onEnd(error);
  };

  const deliver = (message: ChatWatchMessage) => {
    if ('watching' in message) {
      viewer = message.watching.viewer;
      handlers.onWatching?.(viewer);
    } else if ('opened' in message) handlers.onOpened(message.opened);
    else if ('events' in message) handlers.onEvents(message.events);
    else if ('desktop' in message) handlers.onDesktop?.(message.desktop);
    else if ('appRequest' in message) handlers.onAppRequest?.(message.appRequest);
    else if ('followed' in message) handlers.onFollowed?.(message.followed);
    else if ('error' in message) end(message.error);
  };

  const channel = new Channel<ChatWatchMessage>((message) => {
    if (isOver) return;
    try {
      deliver(message);
    } finally {
      handled += 1;
      void acknowledge();
    }
  });

  shell.chatWatchOpen(params, channel).then(
    (opened) => {
      handle = opened;
      if (isOver) void shell.chatWatchClose(opened).catch(() => {});
      else void acknowledge();
    },
    (error: unknown) => end(toApiError(error)),
  );

  return {
    viewer: () => viewer,
    close() {
      if (isOver) return;
      isOver = true;
      if (handle !== null) void shell.chatWatchClose(handle).catch(() => {});
    },
  };
}
