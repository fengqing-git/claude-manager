// The scripted Claude Code the preview's daemon starts in a chat host's `terminal` role: for a
// 駕駛員 conversation and for a chat tab alike. What the daemon types goes in through its box, and
// its footer shows the permission mode its session runs in.
import type { TerminalHandlers, TerminalSession } from '../../client';
import { apiError } from '../../errors';
import type { ApiError } from '../../types';
import type { MockCliSession } from '../cli';
import type { MockRuntime } from '../runtime';
import { createClaudeProgram } from '../scripts/claude';
import type { ProgramContext, ScriptProgram } from '../scripts/program';

/** A `claude` that cannot start says so a moment after it was started, before any hello. */
const FAILURE_MS = 300;

export interface ClaudeStart {
  account: ProgramContext['account'];
  cwd: string;
  /** Its session: the mode its footer shows, the prompts it took. */
  cli: MockCliSession;
  columns: number;
  /** What it prints in place of starting, before it exits; null when it starts. */
  failure?: string | null;
}

/** One `claude` of a chat host: the program a held role opens, and the keys typed into it. */
export class ClaudeOpener {
  private program: ScriptProgram | null = null;
  /** What its held role hears of it. */
  private handlers: TerminalHandlers | null = null;

  constructor(
    private readonly runtime: MockRuntime,
    private readonly start: ClaudeStart,
  ) {}

  /** Starts it, as `HeldRole` opens its program. */
  readonly open = (handlers: TerminalHandlers): TerminalSession => {
    const decoder = new TextDecoder();
    const encoder = new TextEncoder();
    const { failure = null } = this.start;
    let columns = this.start.columns;
    let isClosed = false;
    const program = createClaudeProgram(
      {
        write: (text) => {
          if (!isClosed) handlers.onData(encoder.encode(text));
        },
        exit: (code) => {
          if (!isClosed) handlers.onEvent({ exit: { code } });
        },
        schedule: (milliseconds, task) => void this.runtime.schedule(milliseconds, task),
        columns: () => columns,
        cwd: this.start.cwd,
        account: this.start.account,
      },
      failure,
      this.start.cli,
    );
    this.program = program;
    this.handlers = handlers;
    handlers.onEvent({ ready: {} });
    if (failure === null) program.start();
    else this.runtime.schedule(FAILURE_MS, () => program.start());
    return {
      write: (data) => program.input(typeof data === 'string' ? data : decoder.decode(data)),
      pasteImage: () => Promise.reject(apiError('invalid_request', 'no images here')),
      captureClipboardImage: async () => null,
      resize: (cols) => {
        columns = cols;
        program.resize();
      },
      ack: () => {},
      close: () => {
        isClosed = true;
        program.dispose();
      },
    };
  };

  /** Keys as the person, or the daemon, types them. */
  type(text: string): void {
    this.program?.input(text);
  }

  /** Its account stops: it ends with it, as the daemon tells a held role. */
  endWithAccount(instance: string): void {
    const handlers = this.handlers;
    this.handlers = null;
    this.program?.dispose();
    handlers?.onEvent({ notice: { code: 'instance_stopping', instance } });
    handlers?.onEvent({ exit: { signal: 'HUP' } });
  }
}

/** In place of a `claude` the daemon would not start: the role fails with why. */
export function refusedClaude(
  runtime: MockRuntime,
  error: ApiError,
): (handlers: TerminalHandlers) => TerminalSession {
  return (handlers) => {
    runtime.schedule(60, () => handlers.onEvent({ error }));
    return {
      write: () => {},
      pasteImage: () => Promise.reject(error),
      captureClipboardImage: async () => null,
      resize: () => {},
      ack: () => {},
      close: () => {},
    };
  };
}
