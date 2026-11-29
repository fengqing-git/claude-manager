import { type InputMessage, LIMITS, type WindowCommand } from './protocol';

export interface InputHost {
  input(events: InputMessage[]): Promise<void>;
  paste(): Promise<void>;
  windowCommand(command: WindowCommand): Promise<void>;
}

type Item =
  | { kind: 'input'; event: InputMessage }
  | { kind: 'paste' }
  | { kind: 'command'; command: WindowCommand };

/**
 * Sends input to the shell in order, one command at a time. What arrives within one task goes
 * as one `desktop_input`; while a call is out, pointer motion and preedit keep only their
 * latest state and scrolling adds up, so a slow shell gets fewer, not later, events.
 */
export class Outbox {
  private readonly queue: Item[] = [];
  private isScheduled = false;
  private isSending = false;
  private hasWarned = false;

  constructor(private readonly host: InputHost) {}

  input(event: InputMessage): void {
    const last = this.queue.at(-1);
    if (last?.kind === 'input' && merge(last.event, event)) return;
    this.queue.push({ kind: 'input', event });
    this.schedule();
  }

  paste(): void {
    this.queue.push({ kind: 'paste' });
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
            events.push((this.queue.shift() as { event: InputMessage }).event);
          }
          await this.send(() => this.host.input(events));
        } else {
          this.queue.shift();
          await this.send(() =>
            item.kind === 'paste' ? this.host.paste() : this.host.windowCommand(item.command),
          );
        }
      }
    } finally {
      this.isSending = false;
    }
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

/** Folds `next` into `last` when only the latest state matters; true when it did. */
function merge(last: InputMessage, next: InputMessage): boolean {
  if (last.type === 'pointer_motion' && next.type === 'pointer_motion' && last.id === next.id) {
    last.x = next.x;
    last.y = next.y;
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
  if (last.type === 'preedit' && next.type === 'preedit') {
    last.text = next.text;
    last.cursor_begin = next.cursor_begin;
    last.cursor_end = next.cursor_end;
    return true;
  }
  return false;
}
