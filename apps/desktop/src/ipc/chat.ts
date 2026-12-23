import type { ChatWatch, ChatWatchHandlers, DaemonClient } from './client';
import type {
  AddChatFile,
  AddChatImage,
  AskChat,
  ChatAskAnswer,
  ChatCommand,
  ChatCommandResult,
  ChatDesktop,
  ChatDesktopCommand,
  ChatDesktopQuery,
  ChatFileAdded,
  ChatHello,
  ChatHelloReply,
  ChatImageAdded,
  ChatImageChunk,
  ChatImageQuery,
  ChatItemsPage,
  ChatItemsQuery,
  ChatListPage,
  ChatListQuery,
  ChatSendQuery,
  ChatSendState,
  ChatStarted,
  ItemTextPage,
  ItemTextQuery,
  MarkChatSeen,
  StartChat,
  SubSessionModels,
  SubSessionSwitches,
  WatchChatParams,
} from './types';

/**
 * The conversations the daemon runs (`docs/daemon-chat/stage2.md`), one typed function per
 * `chat.*` method. Failures are `DaemonError`s, as with `call`.
 */
export interface ChatCalls {
  hello(params: ChatHello): Promise<ChatHelloReply>;
  list(params: ChatListQuery): Promise<ChatListPage>;
  items(params: ChatItemsQuery): Promise<ChatItemsPage>;
  itemText(params: ItemTextQuery): Promise<ItemTextPage>;
  image(params: ChatImageQuery): Promise<ChatImageChunk>;
  addImage(params: AddChatImage): Promise<ChatImageAdded>;
  addFile(params: AddChatFile): Promise<ChatFileAdded>;
  start(params: StartChat): Promise<ChatStarted>;
  command(params: ChatCommand): Promise<ChatCommandResult>;
  seen(params: MarkChatSeen): Promise<void>;
  desktop(params: ChatDesktopQuery): Promise<ChatDesktop>;
  desktopCommand(params: ChatDesktopCommand): Promise<void>;
  ask(params: AskChat): Promise<ChatAskAnswer>;
  sendState(params: ChatSendQuery): Promise<ChatSendState>;
  subSessionModels(params: ChatDesktopQuery): Promise<SubSessionModels>;
  switchSubSessions(params: ChatDesktopQuery): Promise<SubSessionSwitches>;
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
    addFile: (params) => client.call('chat.addFile', params),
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
    sendState: (params) => client.call('chat.sendState', params),
    subSessionModels: (params) => client.call('chat.subSessionModels', params),
    switchSubSessions: (params) => client.call('chat.switchSubSessions', params),
    watch: (params, handlers) => client.watchChat(params, handlers),
  };
}
