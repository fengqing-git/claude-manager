// Building blocks for the mock's scripted transcripts: items as the daemon reads them from each
// helper's output, and a script that lays them out in beats with the pauses between them.
import type { TeamJobItem, TeamOutputStream, TeamTodoStatus } from '../../types';

/** One moment of a run: what it adds to the transcript after `wait` milliseconds. */
export interface Beat {
  wait: number;
  items: TeamJobItem[];
}

/** How a run ends: its last words, and what the task's report starts with. */
export interface RunEnd {
  text: string;
  summary: string;
  isError?: boolean;
  durationMs?: number;
  inputTokens?: number;
  outputTokens?: number;
}

export interface Run {
  beats: Beat[];
  end: RunEnd;
}

/** A task's transcript: what already happened, and for a running task what it does next. */
export interface JobTranscript {
  past: TeamJobItem[];
  ahead?: Run;
}

export const started = (model?: string, session?: string): TeamJobItem => ({
  kind: 'started',
  ...(model ? { model } : {}),
  ...(session ? { session } : {}),
});

export const fromLeader = (text: string): TeamJobItem => ({
  kind: 'message',
  from: 'leader',
  text,
  images: [],
});

/** The helper writing to the main account (its `message_main_account` tool). */
export const toLeader = (text: string): TeamJobItem => ({
  kind: 'message',
  from: 'helper',
  text,
  images: [],
});

export const fromUser = (text: string, id?: string): TeamJobItem => ({
  kind: 'message',
  from: 'user',
  text,
  images: [],
  ...(id ? { id } : {}),
});

export const delivery = (
  id: string,
  state: 'queued' | 'sent' | 'delivered' | 'failed',
  reason?: string,
): TeamJobItem => ({ kind: 'delivery', id, state, ...(reason ? { reason } : {}) });

export const say = (text: string, group?: string): TeamJobItem => ({
  kind: 'text',
  text,
  ...(group ? { group } : {}),
});

export const think = (text: string): TeamJobItem => ({ kind: 'thinking', text });

export const todos = (
  items: readonly (readonly [string, TeamTodoStatus, string?])[],
): TeamJobItem => ({
  kind: 'todos',
  items: items.map(([content, status, activeForm]) => ({
    content,
    status,
    ...(activeForm ? { activeForm } : {}),
  })),
});

export const out = (text: string, stream: TeamOutputStream = 'stdout'): TeamJobItem => ({
  kind: 'output',
  stream,
  text,
});

export const notice = (text: string, isError = false): TeamJobItem => ({
  kind: 'notice',
  text,
  isError,
});

export function finished(end: RunEnd): TeamJobItem {
  return {
    kind: 'finished',
    isError: end.isError ?? false,
    text: end.text,
    ...(end.durationMs === undefined ? {} : { durationMs: end.durationMs }),
    ...(end.inputTokens === undefined ? {} : { inputTokens: end.inputTokens }),
    ...(end.outputTokens === undefined ? {} : { outputTokens: end.outputTokens }),
  };
}

function paced(beats: readonly Beat[], pace: number): Beat[] {
  return beats.map((beat) => ({
    ...beat,
    wait: beat.wait >= 1000 ? Math.round(beat.wait * pace) : beat.wait,
  }));
}

/** Writes a run beat by beat; `mark` notes where the past ends for a task still at work. */
export class Script {
  readonly beats: Beat[] = [];
  private calls = 0;
  private split: number | null = null;

  constructor(private readonly prefix: string) {}

  at(wait: number, ...items: TeamJobItem[]): this {
    this.beats.push({ wait, items });
    return this;
  }

  /** Starts a tool call; its result comes in a later beat, under the returned id. */
  call(wait: number, name: string, input: unknown): string {
    this.calls += 1;
    const id = `${this.prefix}-${String(this.calls).padStart(3, '0')}`;
    this.at(wait, { kind: 'tool', id, name, input });
    return id;
  }

  result(wait: number, id: string, output: string, isError = false): this {
    return this.at(wait, { kind: 'toolResult', id, output, isError });
  }

  /** A call and what it gave back, `took` apart. */
  tool(wait: number, name: string, input: unknown, output: string, took = 900, isError = false) {
    return this.result(took, this.call(wait, name, input), output, isError);
  }

  /** One message, streamed in pieces that share a group. */
  stream(wait: number, group: string, pieces: readonly string[], gap = 420): this {
    pieces.forEach((piece, index) => {
      this.at(index === 0 ? wait : gap, say(piece, `${this.prefix}-${group}`));
    });
    return this;
  }

  mark(): this {
    this.split = this.beats.length;
    return this;
  }

  /** Everything as the past: a run that ended (with `end`, when it did). */
  done(end?: RunEnd): JobTranscript {
    const past = this.beats.flatMap((beat) => beat.items);
    return { past: end ? [...past, finished(end)] : past };
  }

  /**
   * The past up to the mark, and the rest still to play. `pace` stretches the longer pauses
   * (tools at work, thinking) and leaves the quick ones, such as a message streaming, alone.
   */
  playing(end: RunEnd, pace = 1): JobTranscript {
    const split = this.split ?? this.beats.length;
    return {
      past: this.beats.slice(0, split).flatMap((beat) => beat.items),
      ahead: { beats: paced(this.beats.slice(split), pace), end },
    };
  }

  /** All of it still to play, as a run of its own. */
  run(end: RunEnd, pace = 1): Run {
    return { beats: paced(this.beats, pace), end };
  }
}

/** Numbered lines, as Claude Code's Read gives a file back. */
export function numbered(text: string, from = 1): string {
  return text
    .split('\n')
    .map((line, index) => `${String(from + index).padStart(6, ' ')}\t${line}`)
    .join('\n');
}
