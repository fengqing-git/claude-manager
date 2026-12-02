// Claude's reply in a conversation the preview's daemon runs: its words streamed a few characters
// at a time into one item, then the turn's end with its numbers.
import type { ChatItem } from '@/gen/proto';
import type { MockRuntime } from '../runtime';
import { type ChatLog, IDLE, type LoggedChat } from './chatLog';

const PIECE = /.{1,6}/gsu;
const WORD_MS = 90;
/** Claude thinks a moment before its first words. */
const FIRST_MS = 600;

export interface ReplyOptions {
  /** False once the turn was stopped or something else took over: nothing more is written. */
  isGoing(): boolean;
  /** The turn ended by itself. */
  onDone(): void;
  /** How long the words take in all; a few characters every 90 ms otherwise. */
  durationMs?: number;
}

export interface Reply {
  readonly item: ChatItem;
  /** What was written so far. */
  written(): string;
}

/** The reply's item settled with what was written: what a stopped turn keeps. */
export function settledReply(reply: Reply): ChatItem {
  return { ...reply.item, body: { kind: 'assistant', text: reply.written(), isStreaming: false } };
}

export function streamReply(
  runtime: MockRuntime,
  log: ChatLog,
  logged: LoggedChat,
  text: string,
  options: ReplyOptions,
): Reply {
  const pieces = text.match(PIECE) ?? [];
  const step = options.durationMs ? options.durationMs / Math.max(1, pieces.length) : WORD_MS;
  const item = log.add(logged, { kind: 'assistant', text: '', isStreaming: true });
  let written = '';
  const reply: Reply = { item, written: () => written };
  pieces.forEach((piece, index) => {
    runtime.schedule(FIRST_MS + index * step, () => {
      if (!options.isGoing()) return;
      written += piece;
      log.append(logged, item.id, piece);
    });
  });
  const durationMs = FIRST_MS + 100 + pieces.length * step;
  runtime.schedule(durationMs, () => {
    if (!options.isGoing()) return;
    log.change(logged, settledReply(reply));
    log.add(logged, {
      kind: 'turnEnd',
      reason: 'done',
      files: [],
      durationMs: Math.round(durationMs),
      tokens: { input: 1800, output: written.length * 2, cacheRead: 52_000, cacheWrite: 900 },
    });
    log.setStatus(logged, IDLE);
    options.onDone();
  });
  return reply;
}
