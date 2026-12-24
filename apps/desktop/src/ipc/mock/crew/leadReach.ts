// How a person's message reaches 駕駛員 while its turn runs, as the daemon does it (docs/crew.md,
// 使用者說話立刻回): into Claude Code's box at once, read at its next step; a command that runs is
// moved to the background for it; a turn that still does not read it is stopped. A task's member
// reads it at its next step, and nothing is done to its turn. Quicker here than there.
import type { ItemBody, QueuedMessage, QueuedStage } from '@/gen/proto';
import { type ChatLog, IDLE } from '../chats/chatLog';
import { settledReply } from '../chats/chatReply';
import type { MockRuntime } from '../runtime';
import type { Conversation } from './leadLog';

/** What the preview's Claude does that keeps it from its next step: `held` until it is stopped. */
export type Busy = 'command' | 'thinking' | 'compacting' | 'held';

const LIVE = {
  handed: 300,
  step: 1400,
  command: 3000,
  moved: 2500,
  thinking: 8000,
  stopped: 2500,
  compacted: 12_000,
};
const QUIET: typeof LIVE = {
  handed: 60,
  step: 250,
  command: 250,
  moved: 250,
  thinking: 250,
  stopped: 250,
  compacted: 600,
};

const BUSY_COMMAND: ItemBody = {
  kind: 'tool',
  call: 'c-busy',
  name: 'Bash',
  category: 'command',
  group: 'c-busy',
  target: 'cargo build --release',
  state: 'running',
  isBlocked: false,
  input: { command: 'cargo build --release' } as never,
};

export class LeadReach {
  private readonly after: typeof LIVE;

  constructor(
    private readonly runtime: MockRuntime,
    private readonly log: ChatLog,
    /** Claude goes on in the turn, or in a new one, with what it read. */
    private readonly answer: (conversation: Conversation, text: string, isNewTurn: boolean) => void,
  ) {
    this.after = runtime.options.live ? LIVE : QUIET;
  }

  /** For the preview and the tests: a turn runs that does not get to its next step by itself. */
  keepBusy(conversation: Conversation, busy: Busy): void {
    conversation.busy = busy;
    conversation.turn += 1;
    this.log.setStatus(conversation, {
      state: 'replying',
      isLive: true,
      turnStartedAt: this.runtime.timestamp(),
      turnTokens: 2100,
    });
    if (busy === 'command') conversation.command = this.log.add(conversation, BUSY_COMMAND);
  }

  /** A message waits in the queue and a turn runs: it goes in. */
  hand(conversation: Conversation, entry: QueuedMessage): void {
    this.later(conversation, entry, this.after.handed, () => {
      if (conversation.busy === 'compacting') {
        this.stage(conversation, entry, 'compacting');
        this.later(conversation, entry, this.after.compacted, () => this.read(conversation));
        return;
      }
      this.stage(conversation, entry, 'handed');
      const busy = conversation.isMember ? null : conversation.busy;
      if (busy === 'command') {
        this.later(conversation, entry, this.after.command, () => {
          this.stage(conversation, entry, 'backgrounding');
          this.later(conversation, entry, this.after.moved, () => this.read(conversation));
        });
      } else if (busy === 'thinking') {
        this.later(conversation, entry, this.after.thinking, () => this.interrupt(conversation));
      } else if (busy !== 'held') {
        this.later(conversation, entry, this.after.step, () => this.read(conversation));
      }
    });
  }

  /** The turn stops for what is unread, which is the next one's prompt; false with nothing unread. */
  interrupt(conversation: Conversation): boolean {
    const [entry] = this.unread(conversation);
    if (!entry || conversation.status.state === 'idle') return false;
    for (const each of this.unread(conversation)) this.stage(conversation, each, 'interrupting');
    this.later(conversation, entry, this.after.stopped, () => {
      this.settle(conversation);
      this.log.add(conversation, {
        kind: 'turnEnd',
        reason: 'stopped',
        files: [],
        durationMs: 42_000,
        tokens: { input: 1200, output: 900, cacheRead: 48_000, cacheWrite: 600 },
      });
      this.log.setStatus(conversation, IDLE);
      this.read(conversation, true);
    });
    return true;
  }

  private unread(conversation: Conversation): QueuedMessage[] {
    return conversation.queue.filter((entry) => !entry.isFailed);
  }

  /** `then`, unless the entry left the queue meanwhile or its stage moved on by another hand. */
  private later(
    conversation: Conversation,
    { id }: QueuedMessage,
    milliseconds: number,
    then: () => void,
  ): void {
    const stageNow = () => conversation.queue.find((entry) => entry.id === id)?.stage;
    const before = stageNow();
    this.runtime.schedule(milliseconds, () => {
      if (before !== undefined && stageNow() === before) then();
    });
  }

  private stage(conversation: Conversation, { id }: QueuedMessage, stage: QueuedStage): void {
    this.log.setQueue(
      conversation,
      conversation.queue.map((entry) => (entry.id === id ? { ...entry, stage } : entry)),
    );
  }

  /** Claude read what was handed: each is a row of the conversation, and the answer goes on. */
  private read(conversation: Conversation, isNewTurn = false): void {
    const read = this.unread(conversation).filter((entry) => entry.stage !== 'waiting');
    if (read.length === 0) return;
    this.settle(conversation);
    this.log.setQueue(
      conversation,
      conversation.queue.filter((entry) => !read.includes(entry)),
    );
    for (const { text, images } of read) {
      this.log.add(conversation, { kind: 'user', text, images, fromQueue: true });
    }
    this.answer(conversation, read.at(-1)?.text ?? '', isNewTurn);
  }

  /** What Claude was doing ends where it was. */
  private settle(conversation: Conversation): void {
    conversation.turn += 1;
    conversation.busy = null;
    const { command, reply } = conversation;
    conversation.command = null;
    conversation.reply = null;
    if (command?.body.kind === 'tool') {
      const body = { ...command.body, state: 'done' as const, output: '移到背景繼續執行' };
      this.log.change(conversation, { ...command, body });
    }
    if (reply) this.log.change(conversation, settledReply(reply));
  }
}
