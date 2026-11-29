// One conversation played both ways: the bridge's messages into the app's own reducer, and the
// events the daemon's engine sends for the same messages into the viewer. Each checkpoint
// compares the two `ChatState`s once the known differences it names are applied to the old one.
import type { ChatDesktop, ChatEvent as DaemonEvent } from '@/gen/proto';
import { applyBridgeMessage, type ChatState, INITIAL_CHAT } from '../../chatModel';
import type { BridgeMessage, ChatEvent } from '../../protocol';
import { applyViewerInput, type ChatViewer, createViewer, type ViewerAction } from '../chatViewer';
import { applyKnown, type KnownId } from '../knownDifferences';
import type { ProjectionWords } from '../toCard';
import { toChatState } from '../toChatState';
import { activateView, type ChatViewState, INITIAL_VIEW } from '../viewState';
import { chatRef, DaemonLog, START_MS } from './daemonLog';

export const CLI = '2.1.330';

/** What choosing an option reads as, in words both ways share. */
export const WORDS: ProjectionWords = {
  optionLabel: (option) => `${option.kind} ${option.scope}: ${option.subjects.join(', ')}`,
};

export const DESKTOP: ChatDesktop = {
  chat: chatRef(),
  org: { usesPluginDir: true, pluginVersion: '0.1.3', tier: 'user', hasSkippedPrompt: false },
  plan: [],
  commands: [],
  modes: {
    isSwitchingFast: false,
    outputStyles: [],
    isStyleListComplete: false,
    isStyleLocked: false,
    isSwitchingStyle: false,
  },
  ultracode: { isOn: false, isSwitching: false, unanswered: 0 },
  streamChars: 0,
  tasks: [],
};

export interface Checkpoint {
  label: string;
  known: readonly KnownId[];
  captures: Readonly<Record<string, ChatState>>;
  old: ChatState;
  expected: ChatState;
  actual: ChatState;
}

export class Parity {
  old: ChatState;
  log = new DaemonLog();
  viewer: ChatViewer;
  view: ChatViewState = activateView(INITIAL_VIEW, CLI);
  frame: ChatDesktop = DESKTOP;
  now = START_MS;
  readonly checkpoints: Checkpoint[] = [];
  readonly actions: ViewerAction[] = [];
  private readonly captures: Record<string, ChatState> = {};

  /** An open, idle conversation both ways: as `hello` left it, and as its snapshot gives it. */
  constructor() {
    const hello: BridgeMessage = {
      type: 'hello',
      protocol: 2,
      cli: CLI,
      model: 'claude-opus-5-5',
      effort: null,
      session: chatRef().session,
      plugin: '0.1.3',
      tier: 'user',
      managed: null,
      baseRef: null,
    };
    const ready: BridgeMessage = {
      type: 'ready',
      pluginDir: '/p',
      rendezvous: '/r.json',
      cli: CLI,
      marketplace: null,
    };
    const opened = [ready, hello].reduce(
      (state, message) => applyBridgeMessage(state, message, this.now),
      INITIAL_CHAT,
    );
    this.old = {
      ...opened,
      phase: 'active',
      cli: CLI,
      model: 'claude-opus-5-5',
      effort: 'xhigh',
      sessionId: chatRef().session,
      pane: 'chat',
      // `/model` was read, its rows without words of their own: `controls` scenario has those.
      modelChoices: [
        { value: 'opus', name: 'Opus 5.5' },
        { value: 'sonnet', name: 'Sonnet 5.5' },
      ],
      modelRead: 'done',
    };
    const step = applyViewerInput(createViewer(chatRef()), {
      kind: 'opened',
      opened: this.log.opened(),
    });
    this.viewer = applyViewerInput(step.viewer, { kind: 'desktop', desktop: this.frame }).viewer;
  }

  at(ms: number): this {
    this.now = ms;
    this.log.at(ms);
    return this;
  }

  bridge(...messages: BridgeMessage[]): this {
    for (const message of messages) this.old = applyBridgeMessage(this.old, message, this.now);
    return this;
  }

  event(...events: ChatEvent[]): this {
    return this.bridge(...events.map((event): BridgeMessage => ({ type: 'event', event })));
  }

  /** What the app's own engine did beside its reducer: a store action, a switch it made. */
  app(change: (state: ChatState) => ChatState): this {
    this.old = change(this.old);
    return this;
  }

  /** This window's own state, on the new way. */
  screen(change: (view: ChatViewState) => ChatViewState): this {
    this.view = change(this.view);
    return this;
  }

  deliver(): this {
    if (this.log.pending().length === 0) return this;
    const step = applyViewerInput(this.viewer, { kind: 'events', batch: this.log.batch() });
    this.viewer = step.viewer;
    this.actions.push(...step.actions);
    return this;
  }

  /** The desktop's frame, whole, after the events before it. */
  desktop(patch: Partial<ChatDesktop>): this {
    this.deliver();
    this.frame = { ...this.frame, ...patch };
    this.viewer = applyViewerInput(this.viewer, { kind: 'desktop', desktop: this.frame }).viewer;
    return this;
  }

  /** Events a scenario hands to the viewer itself, as a stream would. */
  raw(events: DaemonEvent[]): this {
    this.deliver();
    const batch = { chat: this.log.chat, epoch: this.log.epoch, events, next: this.log.next };
    const step = applyViewerInput(this.viewer, { kind: 'events', batch });
    this.viewer = step.viewer;
    this.actions.push(...step.actions);
    return this;
  }

  /**
   * `/clear`'s successor is named: the old log ends with `cleared`, the stream says `followed`
   * and goes on with the successor's snapshot, and its desktop frame.
   */
  follow(next: DaemonLog, desktop: Partial<ChatDesktop> = {}): this {
    this.log.cleared(next.chat);
    this.deliver();
    for (const input of [
      { kind: 'followed', chat: next.chat },
      { kind: 'opened', opened: next.opened() },
    ] as const) {
      const step = applyViewerInput(this.viewer, input);
      this.viewer = step.viewer;
      this.actions.push(...step.actions);
    }
    this.log = next;
    return this.desktop({ ...desktop, chat: next.chat });
  }

  /** The person looked at the tab since its turn ended, both ways. */
  seen(): this {
    this.deliver();
    this.old = { ...this.old, hasUnseenEnd: false };
    this.viewer = applyViewerInput(this.viewer, { kind: 'seen' }).viewer;
    return this;
  }

  /** A window that opens the conversation now, as a reload does: a snapshot, then the frame. */
  reload(): this {
    this.deliver();
    const step = applyViewerInput(createViewer(this.log.chat), {
      kind: 'opened',
      opened: this.log.opened(),
    });
    this.viewer = applyViewerInput(step.viewer, { kind: 'desktop', desktop: this.frame }).viewer;
    return this;
  }

  capture(name: string): this {
    this.captures[name] = this.old;
    return this;
  }

  check(label: string, known: readonly KnownId[] = []): this {
    this.deliver();
    this.checkpoints.push({
      label,
      known,
      captures: { ...this.captures },
      old: this.old,
      expected: applyKnown(this.old, known, { captures: this.captures }),
      actual: toChatState(this.viewer, this.view, WORDS),
    });
    return this;
  }
}
