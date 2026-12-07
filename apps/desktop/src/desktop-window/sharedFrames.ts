/**
 * Frames that arrive as WebView2 shared buffers (Windows). The shell posts a large frame with
 * `{ channel, index }` instead of sending it through Tauri's `fetch`, and this hands it to the
 * Tauri channel under that index, so the channel's own ordering holds whichever way each
 * message came. The buffer is read-only: writing to it crashes the renderer, and every
 * reader of a frame (`parseFrame`, `decompressSizePrepended`) only reads.
 *
 * It depends on one Tauri internal, `__TAURI_INTERNALS__.runCallback`, which the shell's own
 * inline fallback uses too (`shared_frames/inline.rs`). Without it, or without
 * `window.chrome.webview` (macOS), the page says it cannot take shared buffers and the shell
 * sends everything the usual way.
 */

interface SharedBufferEvent extends Event {
  /** What the shell posted with the buffer, already parsed. */
  readonly additionalData?: unknown;
  getBuffer(): ArrayBuffer;
}

interface WebViewBridge {
  addEventListener(
    type: 'sharedbufferreceived',
    listener: (event: SharedBufferEvent) => void,
  ): void;
  removeEventListener(
    type: 'sharedbufferreceived',
    listener: (event: SharedBufferEvent) => void,
  ): void;
  releaseBuffer(buffer: ArrayBuffer): void;
}

interface Internals {
  runCallback(id: number, data: unknown): void;
}

interface Surroundings {
  chrome?: { webview?: Partial<WebViewBridge> };
  __TAURI_INTERNALS__?: Partial<Internals>;
}

export interface SharedFramesEnvironment {
  readonly bridge: WebViewBridge;
  readonly internals: Internals;
  readonly target: Pick<Window, 'addEventListener' | 'removeEventListener'>;
  readonly warn: (message: string) => void;
}

/** The environment of this page when it can take shared buffers, otherwise null. */
export function detectSharedFrames(
  scope: Surroundings & Pick<Window, 'addEventListener' | 'removeEventListener'> = window,
  warn: (message: string) => void = (message) => console.warn(`desktop window: ${message}`),
): SharedFramesEnvironment | null {
  const bridge = scope.chrome?.webview;
  if (!bridge) return null;
  if (typeof bridge.addEventListener !== 'function' || typeof bridge.releaseBuffer !== 'function') {
    return null;
  }
  const internals = scope.__TAURI_INTERNALS__;
  if (typeof internals?.runCallback !== 'function') {
    warn('Tauri no longer has runCallback; frames stay on the usual transfer');
    return null;
  }
  return {
    bridge: bridge as WebViewBridge,
    internals: internals as Internals,
    target: scope,
    warn,
  };
}

/** Receives the shared buffers of one Tauri channel and releases each exactly once. */
export class SharedFrames {
  /** Buffers handed to the channel and not yet released. */
  private readonly held = new Set<ArrayBuffer>();
  private channel: number | null = null;

  private readonly onBuffer = (event: SharedBufferEvent): void => {
    const buffer = event.getBuffer();
    const data = event.additionalData;
    const index = this.indexFor(data);
    if (index === null) {
      this.give(buffer);
      return;
    }
    this.held.add(buffer);
    this.environment.internals.runCallback(this.channel ?? -1, { message: buffer, index });
  };

  private readonly onPageHide = (): void => this.releaseAll();

  constructor(private readonly environment: SharedFramesEnvironment) {}

  /** Starts taking the buffers posted for the Tauri channel `id`. */
  listen(id: number): void {
    this.channel = id;
    this.environment.bridge.addEventListener('sharedbufferreceived', this.onBuffer);
    this.environment.target.addEventListener('pagehide', this.onPageHide);
  }

  /** Stops, and gives back what the page never got to. */
  close(): void {
    this.environment.bridge.removeEventListener('sharedbufferreceived', this.onBuffer);
    this.environment.target.removeEventListener('pagehide', this.onPageHide);
    this.releaseAll();
    this.channel = null;
  }

  /**
   * A channel handler that gives each shared buffer back once `onMessage` is done with it.
   * `onMessage` must not keep the buffer: its memory is gone afterwards. An error it throws
   * is rethrown outside the call, as Tauri's own scripts do, so the channel's numbering goes
   * on whatever one message does.
   */
  wrap(onMessage: (message: unknown) => void): (message: unknown) => void {
    return (message) => {
      try {
        onMessage(message);
      } catch (error) {
        queueMicrotask(() => {
          throw error;
        });
      } finally {
        if (isArrayBuffer(message)) this.release(message);
      }
    };
  }

  private indexFor(data: unknown): number | null {
    if (typeof data !== 'object' || data === null) return null;
    const { channel, index } = data as { channel?: unknown; index?: unknown };
    if (channel !== this.channel) return null;
    if (typeof index !== 'number' || !Number.isSafeInteger(index) || index < 0) return null;
    return index;
  }

  private release(buffer: ArrayBuffer): void {
    if (this.held.delete(buffer)) this.give(buffer);
  }

  /** Hands the buffer back to WebView2. */
  private give(buffer: ArrayBuffer): void {
    try {
      this.environment.bridge.releaseBuffer(buffer);
    } catch (error) {
      this.environment.warn(`could not release a shared buffer: ${String(error)}`);
    }
  }

  private releaseAll(): void {
    for (const buffer of [...this.held]) this.release(buffer);
  }
}

function isArrayBuffer(value: unknown): value is ArrayBuffer {
  return Object.prototype.toString.call(value) === '[object ArrayBuffer]';
}
