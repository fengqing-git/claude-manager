// A chat tab's turns as the preview's daemon runs them: a message goes in when nothing holds it
// back and waits in the queue otherwise; Claude replies as `tabScripts.ts` says, or waits on a
// card until it is answered; `stop` ends the turn where it is, and the queue's head goes next.
import type { CardAnswer, ChatAction, ChatCommandResult, ChatImage, ChatItem } from '@/gen/proto';
import { apiError, DaemonError } from '../../errors';
import type { MockRuntime } from '../runtime';
import { type ChatLog, IDLE } from './chatLog';
import { settledReply, streamReply } from './chatReply';
import { cliModeOf, type TabChat, type Turn } from './tabChat';
import * as scripts from './tabScripts';

type Send = Extract<ChatAction, { kind: 'send' }>;

/** Claude takes a moment before it asks, or before its next tool. */
const STEP_MS = 600;

export interface TurnHooks {
  /** What the list shows of the conversation changed. */
  listChanged(tab: TabChat): void;
  /** A turn came to its end, however. */
  turnEnded(tab: TabChat): void;
  /** Images `chat.addImage` took, for a message. */
  images(ids: readonly string[]): ChatImage[];
  /** Types a command into the conversation's terminal, as the daemon does. */
  type(tab: TabChat, text: string): void;
}

export class TabTurns {
  constructor(
    private readonly runtime: MockRuntime,
    private readonly log: ChatLog,
    private readonly hooks: TurnHooks,
  ) {}

  send(tab: TabChat, action: Send, key: string): ChatCommandResult {
    if (action.text.startsWith('/') && action.images.length === 0) {
      this.hooks.type(tab, action.text);
      this.log.add(tab, {
        kind: 'command',
        name: action.text.slice(1).split(/\s/)[0] ?? '',
        text: '',
      });
      return { outcome: 'done' };
    }
    // 「立即送出」: the turn ends where it is, and this one goes in its place.
    const isNow = action.when === 'now' && tab.turn !== null && tab.isReady && !tab.relaunch;
    if (isNow) this.interrupt(tab);
    if (!isNow && (this.isHeld(tab) || tab.queue.length > 0)) {
      const entry = {
        ...this.log.queued(tab, key, action.text),
        images: this.hooks.images(action.images),
      };
      this.log.setQueue(tab, [...tab.queue, entry]);
      return { outcome: 'queued', position: tab.queue.length };
    }
    this.begin(tab, action.text, this.hooks.images(action.images), false);
    return { outcome: 'done' };
  }

  /** The queue's head goes in when nothing holds it back. */
  sendNext(tab: TabChat): void {
    if (this.isHeld(tab)) return;
    const [next, ...rest] = tab.queue;
    if (!next || next.isFailed) return;
    this.log.setQueue(tab, rest);
    this.begin(tab, next.text, next.images, true);
  }

  unqueue(tab: TabChat, entry: string, isBackToBox: boolean): ChatCommandResult {
    const found = tab.queue.find((one) => one.id === entry);
    if (!found) throw new DaemonError(apiError('not_found', 'no such entry in the queue'));
    this.log.setQueue(
      tab,
      tab.queue.filter((one) => one.id !== entry),
    );
    return isBackToBox
      ? { outcome: 'withdrawn', text: found.text, images: found.images }
      : { outcome: 'done' };
  }

  /** A head that did not go in goes again, at once or when the turn ends. */
  retry(tab: TabChat): ChatCommandResult {
    const [head, ...rest] = tab.queue;
    if (head?.isFailed) {
      this.log.setQueue(tab, [{ ...head, isFailed: false }, ...rest]);
      this.sendNext(tab);
    }
    return { outcome: 'done' };
  }

  /** Ends the turn where it is; what was written stays. */
  stop(tab: TabChat): ChatCommandResult {
    if (this.interrupt(tab)) this.sendNext(tab);
    return { outcome: 'done' };
  }

  /** The turn ends as stopped, nothing sent after it; false when none ran. */
  interrupt(tab: TabChat): boolean {
    const turn = tab.turn;
    if (!turn) return false;
    tab.turn = null;
    if (turn.reply) this.log.change(tab, settledReply(turn.reply));
    const card = tab.items.find((item) => item.id === tab.asking);
    if (card?.body.kind === 'card') {
      this.log.change(tab, { ...card, body: { ...card.body, state: { state: 'cancelled' } } });
    }
    tab.asking = null;
    this.log.add(tab, { kind: 'turnEnd', reason: 'stopped', files: [] });
    this.log.setStatus(tab, IDLE);
    this.hooks.turnEnded(tab);
    return true;
  }

  answer(tab: TabChat, card: string, given: CardAnswer, viewer?: string): ChatCommandResult {
    const item = tab.items.find((one) => one.id === card);
    if (item?.body.kind !== 'card') {
      throw new DaemonError(apiError('not_found', 'no such card'));
    }
    if (item.body.state.state !== 'pending') return { outcome: 'alreadyAnswered', item };
    const turn = tab.turn;
    if (tab.asking !== card || !turn) throw new DaemonError(apiError('not_found', 'no such card'));
    tab.asking = null;
    const answered: ChatItem = {
      ...item,
      body: {
        ...item.body,
        state: {
          state: 'answered',
          answer: given,
          by: 'desktop',
          at: this.runtime.timestamp(),
          ...(viewer ? { viewer: { id: viewer } } : {}),
        },
      },
    };
    this.log.change(tab, answered);
    const { need: _answered, ...status } = tab.status;
    this.log.setStatus(tab, { ...status, state: 'replying' });
    this.reply(tab, turn, this.followUp(tab, item.body.ask.kind, given));
    return { outcome: 'done' };
  }

  /** Every queued message goes after the turn; nothing holds this one back. */
  isHeld(tab: TabChat): boolean {
    return !tab.isReady || tab.isOver || tab.relaunch !== null || tab.status.state !== 'idle';
  }

  /** A turn begins on `text`, as typed at the terminal or sent from the queue. */
  begin(tab: TabChat, text: string, images: ChatImage[], fromQueue: boolean): void {
    const turn: Turn = { reply: null };
    tab.turn = turn;
    // Its place in Claude Code's record, which going back to it names.
    this.log.add(tab, { kind: 'user', text, images, fromQueue, ref: crypto.randomUUID() });
    if (tab.title === '') tab.title = text.slice(0, 60);
    this.log.setStatus(tab, {
      state: 'replying',
      isLive: true,
      turnStartedAt: this.runtime.timestamp(),
      turnTokens: 0,
    });
    this.hooks.listChanged(tab);
    const script = scripts.scriptFor(text);
    switch (script.kind) {
      case 'reply':
        this.reply(tab, turn, script.text, script.durationMs);
        return;
      case 'tools':
        this.runTools(tab, turn);
        return;
      default:
        this.later(turn, tab, () => this.ask(tab, script.kind));
    }
  }

  private ask(tab: TabChat, kind: 'permission' | 'question' | 'plan'): void {
    const card =
      kind === 'permission'
        ? scripts.permissionCard()
        : kind === 'question'
          ? scripts.questionCard()
          : scripts.planCard();
    const item = this.log.add(tab, { kind: 'card', ...card });
    tab.asking = item.id;
    const status =
      kind === 'permission'
        ? {
            state: 'needsApproval' as const,
            need: { kind: 'approval' as const, tool: 'Bash', subject: 'npm test' },
          }
        : kind === 'question'
          ? { state: 'needsAnswer' as const, need: { kind: 'questions' as const, count: 1 } }
          : { state: 'needsPlanReview' as const, need: { kind: 'planReview' as const } };
    this.log.setStatus(tab, { ...tab.status, ...status, turnTokens: 420 });
    this.hooks.listChanged(tab);
  }

  /** What Claude says once its card was answered, and what the answer changed meanwhile. */
  private followUp(tab: TabChat, kind: string, given: CardAnswer): string {
    if (given.kind === 'permission') {
      const isAllowed = given.decision === 'allow' || given.decision === 'allowSession';
      if (isAllowed) {
        const [, , , test] = scripts.toolCalls(tab.folder);
        if (test) this.log.add(tab, test);
      }
      return scripts.afterPermission(isAllowed);
    }
    if (given.kind === 'question') {
      const first = given.answers[0];
      return scripts.afterQuestion(
        given.isSkipped ? '你的判斷' : (first?.labels[0] ?? first?.other ?? '—'),
      );
    }
    if (given.kind === 'plan' && given.decision.kind === 'approve') {
      const then = given.decision.then;
      tab.cli.setMode(cliModeOf(then));
      tab.controls = { ...tab.controls, mode: then };
      this.log.emit(tab, { kind: 'controlsChanged', controls: tab.controls });
      return scripts.afterPlan(true, '');
    }
    if (given.kind === 'plan' && given.decision.kind === 'keepPlanning') {
      return scripts.afterPlan(false, given.decision.note);
    }
    return kind === 'permission' ? scripts.afterPermission(true) : scripts.AFTER_TOOLS;
  }

  private runTools(tab: TabChat, turn: Turn): void {
    const calls = scripts.toolCalls(tab.folder);
    calls.forEach((call, index) => {
      this.runtime.schedule(STEP_MS * (index + 1), () => {
        if (tab.turn === turn) this.log.add(tab, call);
      });
    });
    this.runtime.schedule(STEP_MS * (calls.length + 1), () => {
      if (tab.turn === turn) this.reply(tab, turn, scripts.AFTER_TOOLS);
    });
  }

  private reply(tab: TabChat, turn: Turn, text: string, durationMs?: number): void {
    turn.reply = streamReply(this.runtime, this.log, tab, text, {
      isGoing: () => tab.turn === turn,
      onDone: () => {
        tab.turn = null;
        this.hooks.turnEnded(tab);
        this.sendNext(tab);
      },
      ...(durationMs ? { durationMs } : {}),
    });
  }

  private later(turn: Turn, tab: TabChat, task: () => void): void {
    this.runtime.schedule(STEP_MS, () => {
      if (tab.turn === turn) task();
    });
  }
}
