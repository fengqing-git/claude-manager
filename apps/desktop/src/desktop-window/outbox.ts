import { type InputMessage, LIMITS, type PointerMotion, type WindowCommand } from './protocol';
import { extend, thin } from './trail';

export interface InputHost {
  input(events: InputMessage[]): Promise<void>;
  /** `isPlain`: without formatting, whoever copied it. */
  paste(isPlain: boolean): Promise<void>;
  windowCommand(command: WindowCommand): Promise<void>;
}

type Item =
  | { kind: 'input'; event: InputMessage }
  | { kind: 'paste'; isPlain: boolean }
  | { kind: 'command'; command: WindowCommand };

/**
 * Sends input to the shell in order, one command at a time. What arrives within one task goes
 * as one `desktop_input`; while a call is out, pointer motion gathers into one trail and
 * scrolling adds up, so a slow shell gets fewer, not later, events. Keys and the steps of a
 * composition all go, each with its own time.
 */
export class Outbox {
  private readonly queue: Item[] = [];
  private isScheduled = false;
  private isSending = false;
  private hasWarned = false;
  /** The time of the last point Linux was given. */
  private lastPoint = Number.NEGATIVE_INFINITY;

  constructor(private readonly host: InputHost) {}

  input(event: InputMessage): void {
    const last = this.queue.at(-1);
    if (last?.kind === 'input' && merge(last.event, event)) return;
    this.queue.push({ kind: 'input', event });
    this.schedule();
  }

  paste(isPlain: boolean): void {
    this.queue.push({ kind: 'paste', isPlain });
    this.schedule();
  }

  command(command: WindowCommand): void {
    this.queue.push({ kind: 'command', command });
    this.schedule();
  }

  private schedule(): void {
    if (this.isScheduled || this.isSending) return;
    this.isScheduled = true;
    queueMicrotask(() => {
      this.isScheduled = false;
      void this.drain();
    });
  }

  private async drain(): Promise<void> {
    if (this.isSending) return;
    this.isSending = true;
    try {
      for (let item = this.queue[0]; item; item = this.queue[0]) {
        if (item.kind === 'input') {
          const events: InputMessage[] = [];
          while (this.queue[0]?.kind === 'input' && events.length < LIMITS.inputEvents) {
            const { event } = this.queue.shift() as { event: InputMessage };
            if (event.type === 'pointer_motion') this.thinTrail(event);
            events.push(event);
          }
          await this.send(() => this.host.input(events));
        } else {
          this.queue.shift();
          await this.send(() =>
            item.kind === 'paste'
              ? this.host.paste(item.isPlain)
              : this.host.windowCommand(item.command),
          );
        }
      }
    } finally {
      this.isSending = false;
    }
  }

  private thinTrail(motion: PointerMotion): void {
    if (motion.trail) motion.trail = thin(motion.trail, this.lastPoint, motion.time);
    this.lastPoint = motion.time;
  }

  private async send(call: () => Promise<void>): Promise<void> {
    try {
      await call();
    } catch (error) {
      // The shell refuses input only when the window is going away; one note is enough.
      if (!this.hasWarned) console.warn('desktop window: the shell refused input', error);
      this.hasWarned = true;
    }
  }
}

/** Folds `next` into `last` when one message can say both; true when it did. */
function merge(last: InputMessage, next: InputMessage): boolean {
  if (last.type === 'pointer_motion' && next.type === 'pointer_motion' && last.id === next.id) {
    last.trail = extend(last.trail ?? [], { x: last.x, y: last.y, time: last.time });
    last.x = next.x;
    last.y = next.y;
    last.time = next.time;
    return true;
  }
  if (
    last.type === 'scroll' &&
    next.type === 'scroll' &&
    last.id === next.id &&
    last.discrete === next.discrete
  ) {
    last.dx += next.dx;
    last.dy += next.dy;
    return true;
  }
  // One keystroke in the input method may report twice: the text, then its caret.
  if (last.type === 'preedit' && next.type === 'preedit' && last.time === next.time) {
    last.text = next.text;
    last.cursor_begin = next.cursor_begin;
    last.cursor_end = next.cursor_end;
    return true;
  }
  return false;
}
