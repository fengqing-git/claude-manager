import type { ChatWatch, ChatWatchHandlers, DaemonClient } from './client';
import { toApiError } from './errors';
import type {
  AddChatImage,
  AskChat,
  ChatAskAnswer,
  ChatCommand,
  ChatCommandResult,
  ChatDesktop,
  ChatDesktopCommand,
  ChatDesktopQuery,
  ChatHello,
  ChatHelloAnswer,
  ChatImageAdded,
  ChatImageChunk,
  ChatImageQuery,
  ChatItemsPage,
  ChatItemsQuery,
  ChatListPage,
  ChatListQuery,
  ChatStarted,
  ItemTextPage,
  ItemTextQuery,
  MarkChatSeen,
  StartChat,
  WatchChatParams,
} from './types';

/**
 * The conversations the daemon runs (`docs/daemon-chat/stage2.md`), one typed function per
 * `chat.*` method. Failures are `DaemonError`s, as with `call`.
 */
export interface ChatCalls {
  hello(params: ChatHello): Promise<ChatHelloAnswer>;
  list(params: ChatListQuery): Promise<ChatListPage>;
  items(params: ChatItemsQuery): Promise<ChatItemsPage>;
  itemText(params: ItemTextQuery): Promise<ItemTextPage>;
  image(params: ChatImageQuery): Promise<ChatImageChunk>;
  addImage(params: AddChatImage): Promise<ChatImageAdded>;
  start(params: StartChat): Promise<ChatStarted>;
  command(params: ChatCommand): Promise<ChatCommandResult>;
  seen(params: MarkChatSeen): Promise<void>;
  desktop(params: ChatDesktopQuery): Promise<ChatDesktop>;
  desktopCommand(params: ChatDesktopCommand): Promise<void>;
  ask(params: AskChat): Promise<ChatAskAnswer>;
  /** `chat.watch`: one place of this window becomes a viewer of the conversation. */
  watch(params: WatchChatParams, handlers: ChatWatchHandlers): ChatWatch;
}

export function chatCalls(client: DaemonClient): ChatCalls {
  return {
    hello: (params) => client.call('chat.hello', params),
    list: (params) => client.call('chat.list', params),
    items: (params) => client.call('chat.items', params),
    itemText: (params) => client.call('chat.itemText', params),
    image: (params) => client.call('chat.image', params),
    addImage: (params) => client.call('chat.addImage', params),
    start: (params) => client.call('chat.start', params),
    command: (params) => client.call('chat.command', params),
    seen: async (params) => {
      await client.call('chat.seen', params);
    },
    desktop: (params) => client.call('chat.desktop', params),
    desktopCommand: async (params) => {
      await client.call('chat.desktopCommand', params);
    },
    ask: (params) => client.call('chat.ask', params),
    watch: (params, handlers) => client.watchChat(params, handlers),
  };
}

/**
 * Why `chat.start` was turned away with the new engine off: by the person's choice or the build
 * (`engineOff`), or by the server for everyone (`enginePaused`).
 */
export type ChatEngineRefusal = 'engineOff' | 'enginePaused';

export function engineRefusalOf(error: unknown): ChatEngineRefusal | null {
  const apiError = toApiError(error);
  if (apiError.code !== 'invalid_request') return null;
  const reason = apiError.params?.reason;
  return reason === 'engineOff' || reason === 'enginePaused' ? reason : null;
}

/**
 * Whether the background service turned a `chat.*` request or watch away as something it does
 * not take: an older one, one whose chat service isn't in yet, or one whose new engine is off or
 * paused. The tab then runs as in stage 1.
 */
export function isChatUnsupported(error: unknown): boolean {
  const apiError = toApiError(error);
  return (
    apiError.code === 'invalid_request' &&
    (apiError.params?.reason === 'unsupported' || engineRefusalOf(apiError) !== null)
  );
}
