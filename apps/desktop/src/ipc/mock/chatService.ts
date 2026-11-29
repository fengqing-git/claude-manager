import type { ChatWatch, ChatWatchHandlers } from '../client';
import { apiError, DaemonError } from '../errors';
import type { MethodName } from '../methods';
import type {
  ApiError,
  Capability,
  ChatEnginePreference,
  ChatEngineSwitch,
  ChatHelloAnswer,
} from '../types';
import type { MockRuntime } from './runtime';

type AnyHandler = (params: unknown) => unknown;

/**
 * What decides the new conversation engine while the person's own choice is 「自動」: the build's
 * default off (as a release build) or on (as a development build), or the server pausing it for
 * everyone, which no choice overrides. `?chatEngine=<state>` picks one for the browser preview,
 * `scenarios.chatEngine` switches at any time.
 */
export const MOCK_CHAT_ENGINES = ['off', 'paused', 'on'] as const;

export type MockChatEngine = (typeof MOCK_CHAT_ENGINES)[number];

export function chatEngineFromUrl(): MockChatEngine {
  if (typeof window === 'undefined') return 'off';
  const value = new URLSearchParams(window.location.search).get('chatEngine');
  return MOCK_CHAT_ENGINES.find((state) => state === value) ?? 'off';
}

/** What a daemon that runs desktop tabs can do beyond the base contract. */
const CAPABILITIES: Capability[] = [
  'images',
  'queue',
  'planModes',
  'fullAccess',
  'itemText',
  'history',
  'slashCommands',
  'tasks',
  'subSessions',
  'terminal',
  'desktopControls',
  'imageParts',
  'skipQuestions',
];

/**
 * The daemon's engine switch (`cm_model::ChatEnginePreference::choose`): the person's `app`, then
 * the server's pause, then the person's `daemon`, then the build's default. The build's default
 * off goes unsaid, as the mock always answered it.
 */
export class MockChatEngineSwitch {
  state: MockChatEngine = chatEngineFromUrl();

  constructor(private readonly preference: () => ChatEnginePreference) {}

  answer(): ChatEngineSwitch {
    const preference = this.preference();
    if (preference === 'app') return { isOn: false, reason: 'preference' };
    if (this.state === 'paused') return { isOn: false, reason: 'server' };
    if (preference === 'daemon') return { isOn: true, reason: 'preference' };
    return this.state === 'on' ? { isOn: true, reason: 'build' } : { isOn: false };
  }

  /** What `chat.start` is refused with: the engine off or paused, else no chat service yet. */
  startRefusal(): ApiError {
    const engine = this.answer();
    if (engine.isOn) return chatUnsupported();
    return engine.reason === 'server'
      ? apiError('invalid_request', 'the server paused the new engine', { reason: 'enginePaused' })
      : apiError('invalid_request', 'the new engine is off', { reason: 'engineOff' });
  }
}

/** What a background service without its chat service says to every `chat.*` but the hello. */
function chatUnsupported(): ApiError {
  return apiError('invalid_request', 'the chat service is not supported yet', {
    reason: 'unsupported',
  });
}

/**
 * The daemon's chat service isn't simulated yet: `chat.hello` says whether tabs that start now
 * would run on its engine, `chat.start` is refused as the engine being off or paused, or else as
 * unsupported, and so is the rest of `chat.*`: every tab starts as in stage 1.
 */
export function chatHandlers(
  engine: MockChatEngineSwitch,
): Partial<Record<MethodName, AnyHandler>> {
  const refuse = () => {
    throw new DaemonError(chatUnsupported());
  };
  const hello = (): ChatHelloAnswer => ({
    protocol: 1,
    minProtocol: 1,
    capabilities: [...CAPABILITIES],
    engine: engine.answer(),
  });
  return {
    'chat.hello': hello,
    'chat.list': refuse,
    'chat.items': refuse,
    'chat.itemText': refuse,
    'chat.image': refuse,
    'chat.addImage': refuse,
    'chat.start': () => {
      throw new DaemonError(engine.startRefusal());
    },
    'chat.command': refuse,
    'chat.seen': refuse,
    'chat.desktop': refuse,
    'chat.desktopCommand': refuse,
    'chat.ask': refuse,
    // No conversation runs on the daemon's engine here.
    'chat.runningTasks': () => [],
  };
}

/** `chat.watch` refused the way the shell hands on the daemon's refusal: as its end. */
export function refuseWatch(runtime: MockRuntime, handlers: ChatWatchHandlers): ChatWatch {
  let isOver = false;
  const cancel = runtime.schedule(runtime.options.latency, () => {
    if (isOver) return;
    isOver = true;
    handlers.onEnd(chatUnsupported());
  });
  return {
    viewer: () => null,
    close() {
      isOver = true;
      cancel();
    },
  };
}
