import type { BarMessage } from '../protocol';

/** The bar's interface once its code has loaded. */
export interface MountedSession {
  show(message: BarMessage): void;
}

/** Draws the bar in `strip`; `end` is the person pressing 「斷開」 for that session. */
export type MountSession = (
  strip: HTMLElement,
  end: (grant: string) => Promise<void>,
) => MountedSession;

export interface SessionSlotOptions {
  /** Over the canvas, where nothing Linux draws reaches. */
  strip: HTMLElement;
  end(grant: string): Promise<void>;
  /** Loads the bar's code, by default its own chunk once there is something to say. */
  load?: () => Promise<MountSession>;
}

/** Code that did not load is asked for again after this long, while the bar is there. */
const RETRY_MS = 1_000;

const loadSession = (): Promise<MountSession> =>
  import('./mountSession').then((module) => module.mountSession);

/**
 * The app's bar in the strip above Linux's window: that someone else operates this computer or,
 * in a linked window, whose computer it is. The page draws nothing of its own until then, so
 * React and the bar load with the first message; the strip's colour is there at once.
 */
export class SessionSlot {
  private current: BarMessage | null = null;
  private mounted: Promise<MountedSession> | null = null;

  constructor(private readonly options: SessionSlotOptions) {}

  show(message: BarMessage): void {
    this.current = message;
    const { strip } = this.options;
    const isOver = message.type === 'session' && message.grant === null;
    strip.dataset.bar = message.type;
    strip.hidden = isOver;
    if (isOver && !this.mounted) return;
    this.mount().then(
      (bar) => {
        if (this.current === message) bar.show(message);
      },
      (error: unknown) => {
        console.error('desktop window: the session bar did not load', error);
        setTimeout(() => {
          if (this.current === message) this.show(message);
        }, RETRY_MS);
      },
    );
  }

  private mount(): Promise<MountedSession> {
    if (!this.mounted) {
      const { strip, end, load = loadSession } = this.options;
      const mounted = load().then((mountSession) => mountSession(strip, (grant) => end(grant)));
      this.mounted = mounted;
      mounted.catch(() => {
        if (this.mounted === mounted) this.mounted = null;
      });
    }
    return this.mounted;
  }
}
