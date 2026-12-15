import { toApiError } from '@/ipc/errors';
import type { PluginPlace } from '@/ipc/types';
import {
  type AppMessage,
  BRIDGE,
  clampHeight,
  isTooLarge,
  MAX_HELD_BYTES,
  MAX_HELD_MESSAGES,
  MAX_SENDS_PER_SECOND,
  type MessageId,
  type PluginAppearance,
  PORT,
  readPageMessage,
  type SendError,
  sendErrorOf,
  utf8Length,
} from './protocol';
import { createRateLimit, type RateLimit } from './rateLimit';

// One frame's end of the bridge. Which plugin and page it speaks for is fixed when the app made
// the frame; nothing the page sends changes that. It forwards the page's messages as
// `plugin.uiCall` for that plugin and page, and nothing else.

/** Hands `port` to the frame's window; its origin is opaque, so it can't be named. */
export type PostToFrame = (target: Window, message: unknown, transfer: Transferable[]) => void;

const postToFrame: PostToFrame = (target, message, transfer) =>
  target.postMessage(message, '*', transfer);

/** A page may connect again (it reloaded), but not churn the app with it. */
const CONNECTS_PER_SECOND = 5;

export interface FrameBridgeOptions {
  page: string;
  where: PluginPlace;
  /** The look to tell the page, computed by the caller once per change. */
  appearance: () => PluginAppearance;
  /** `plugin.uiCall` with this frame's plugin and page. */
  call: (json: string) => Promise<void>;
  /** Whether the app knows the plugin to be running now. */
  isRunning: () => boolean;
  onConnect: () => void;
  /** The page speaks another version of the bridge. */
  onNeedsNewerApp: () => void;
  /** Settings and toolbar pages: the height the page asked for, within the place's limits. */
  onHeight?: (px: number) => void;
  post?: PostToFrame;
  now?: () => number;
}

export class FrameBridge {
  private port: MessagePort | null = null;
  private held: string[] = [];
  private heldBytes = 0;
  private closed = false;
  private readonly sends: RateLimit;
  private readonly connects: RateLimit;

  constructor(private readonly options: FrameBridgeOptions) {
    this.sends = createRateLimit(MAX_SENDS_PER_SECOND, 1000, options.now);
    this.connects = createRateLimit(CONNECTS_PER_SECOND, 1000, options.now);
  }

  get isConnected(): boolean {
    return this.port !== null;
  }

  /** The page in `target`, this frame's window, asked to connect with `bridge`. */
  connect(target: Window, bridge: number): void {
    if (this.closed || !this.connects.take()) return;
    if (bridge !== BRIDGE) {
      this.options.onNeedsNewerApp();
      return;
    }
    this.port?.close();
    const channel = new MessageChannel();
    const port = channel.port1;
    this.port = port;
    port.onmessage = (event) => void this.receive(port, event.data);
    port.onmessageerror = () => {};
    (this.options.post ?? postToFrame)(target, { type: PORT, bridge: BRIDGE }, [channel.port2]);
    const { page, where } = this.options;
    this.send({ type: 'init', page, where, appearance: this.options.appearance() });
    const held = this.held;
    this.held = [];
    this.heldBytes = 0;
    for (const json of held) this.send({ type: 'message', json });
    this.options.onConnect();
  }

  /** JSON text from the plugin (`plugin.uiMessage`), kept briefly until the page connects. */
  deliver(json: string): void {
    if (this.closed) return;
    if (this.port) {
      this.send({ type: 'message', json });
      return;
    }
    const bytes = utf8Length(json);
    if (this.held.length >= MAX_HELD_MESSAGES || this.heldBytes + bytes > MAX_HELD_BYTES) return;
    this.held.push(json);
    this.heldBytes += bytes;
  }

  appearanceChanged(): void {
    if (this.port) this.send({ type: 'appearance', appearance: this.options.appearance() });
  }

  /** The frame is gone or shows something else now: its port closes, nothing more is kept. */
  close(): void {
    this.closed = true;
    this.port?.close();
    this.port = null;
    this.held = [];
    this.heldBytes = 0;
  }

  private send(message: AppMessage, port: MessagePort | null = this.port): void {
    port?.postMessage(message);
  }

  private async receive(port: MessagePort, data: unknown): Promise<void> {
    const message = readPageMessage(data);
    if (!message || this.closed) return;
    if (message.type === 'height') {
      const px = clampHeight(this.options.where, message.px);
      if (px !== null) this.options.onHeight?.(px);
      return;
    }
    const answer = (id: MessageId, error?: SendError) =>
      this.send(error ? { type: 'sent', id, error } : { type: 'sent', id }, port);
    const { id, json } = message;
    if (isTooLarge(json)) return answer(id, 'too-large');
    if (!this.sends.take()) return answer(id, 'too-often');
    if (!this.options.isRunning()) return answer(id, 'not-running');
    try {
      await this.options.call(json);
      answer(id);
    } catch (error) {
      answer(id, sendErrorOf(toApiError(error).code));
    }
  }
}
