import type { PickerMessage } from '../protocol';
import type { PickerHost } from './pickerWire';

/** The picker's interface once its code has loaded. */
export interface MountedPicker {
  show(message: PickerMessage): void;
  /** Takes the sheet for `request` away; one for another request stays. */
  hide(request: number): void;
}

export interface MountOptions {
  host: PickerHost;
  /** The picker answered or the person left it: it is over for `request`. */
  onDone(request: number): void;
  /** The sheet for `request` has left the screen, its fade included. */
  onGone(request: number): void;
}

export type MountPicker = (options: MountOptions) => MountedPicker;

export interface PickerSlotOptions {
  host: PickerHost;
  /** A picker opened: from now on the page keeps input from Linux. */
  onOpen(): void;
  /** The last sheet has left the screen: the keyboard may go back to Linux's canvas. */
  onGone(): void;
  /** Loads the picker's code, by default its own chunk on the first picker. */
  load?: () => Promise<MountPicker>;
}

const loadPicker = (): Promise<MountPicker> =>
  import('./mountPicker').then((module) => module.mountPicker);

/**
 * The window's one folder picker. The page draws nothing of its own until Claude asks for
 * folders, so React and the picker load on the first request; a request that comes while
 * another is open replaces it.
 */
export class PickerSlot {
  private current: PickerMessage | null = null;
  /** The request whose sheet is on screen, until it has gone. */
  private onScreen: number | null = null;
  private mounted: Promise<MountedPicker> | null = null;

  constructor(private readonly options: PickerSlotOptions) {}

  /** Whether a picker is open: Linux gets no input meanwhile. */
  get isOpen(): boolean {
    return this.current !== null;
  }

  /** Whether a sheet is on screen, as it still is while it fades out; it owns the focus. */
  get isShown(): boolean {
    return this.current !== null || this.onScreen !== null;
  }

  open(message: PickerMessage): void {
    if (this.current?.request === message.request) return;
    const wasOpen = this.current !== null;
    this.current = message;
    if (!wasOpen) this.options.onOpen();
    this.mount().then(
      (picker) => {
        if (this.current !== message) return;
        this.onScreen = message.request;
        picker.show(message);
      },
      (error: unknown) => {
        console.error('desktop window: the folder picker did not load', error);
        // Linux waits for an answer; without a picker the honest one is that nothing was chosen.
        this.options.host.answer(message.request, { kind: 'cancel' }).catch(() => {});
        this.closed(message.request);
      },
    );
  }

  /** The shell closed the picker for `request`, or the picker finished with it. */
  closed(request: number): void {
    if (this.current?.request !== request) return;
    this.current = null;
    // What is on screen may still be the sheet this request was about to replace.
    const shown = this.onScreen;
    if (shown === null) this.options.onGone();
    else this.mounted?.then((picker) => picker.hide(shown)).catch(() => {});
  }

  private gone(request: number): void {
    if (this.onScreen !== request) return;
    this.onScreen = null;
    if (!this.current) this.options.onGone();
  }

  private mount(): Promise<MountedPicker> {
    if (!this.mounted) {
      const load = this.options.load ?? loadPicker;
      const mounted = load().then((mountPicker) =>
        mountPicker({
          host: this.options.host,
          onDone: (request) => this.closed(request),
          onGone: (request) => this.gone(request),
        }),
      );
      this.mounted = mounted;
      // A chunk that failed to load may load on the next try.
      mounted.catch(() => {
        if (this.mounted === mounted) this.mounted = null;
      });
    }
    return this.mounted;
  }
}
