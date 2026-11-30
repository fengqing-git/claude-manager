// The terminals the 監工 conversations run in, in the preview: each its own scripted Claude Code
// behind a chat host no account lists, which the 協作 page watches with `chatHost.attach`. What
// the conversation types goes in through the same box, so a menu open there holds it as it would.
import type { HeldTerminalSession, TerminalHandlers, TerminalSession } from '../../client';
import { apiError } from '../../errors';
import { MockCliSession } from '../cli';
import { HOME } from '../fixtures';
import { HeldRole } from '../heldRole';
import type { MockRuntime } from '../runtime';
import { createClaudeProgram } from '../scripts/claude';
import type { ScriptProgram } from '../scripts/program';

const SIZE = { cols: 96, rows: 28 };

/** The chat host the daemon would make for the conversation `session`. */
export function leadHostOf(session: string): string {
  return `lead-host-${session.slice(-8)}`;
}

export class LeadTerminal {
  readonly role: HeldRole;
  readonly cli = new MockCliSession();
  private program: ScriptProgram | null = null;

  constructor(runtime: MockRuntime, account: string) {
    const decoder = new TextDecoder();
    const encoder = new TextEncoder();
    let columns = SIZE.cols;
    this.role = new HeldRole(
      'terminal',
      SIZE,
      (handlers): TerminalSession => {
        const program = createClaudeProgram(
          {
            write: (text) => handlers.onData(encoder.encode(text)),
            exit: (code) => handlers.onEvent({ exit: { code } }),
            schedule: (milliseconds, task) => void runtime.schedule(milliseconds, task),
            columns: () => columns,
            cwd: `${HOME}/Developer/claude-manager`,
            account: {
              name: account,
              command: 'claude',
              email: null,
              proxyName: null,
              exitIp: null,
            },
          },
          null,
          this.cli,
        );
        this.program = program;
        handlers.onEvent({ ready: {} });
        program.start();
        return {
          write: (data) => program.input(typeof data === 'string' ? data : decoder.decode(data)),
          pasteImage: () => Promise.reject(apiError('invalid_request', 'no images here')),
          captureClipboardImage: async () => null,
          resize: (cols) => {
            columns = cols;
            program.resize();
          },
          ack: () => {},
          close: () => program.dispose(),
        };
      },
      {
        later: (milliseconds, task) => void runtime.schedule(milliseconds, task),
        latency: () => Math.max(40, runtime.options.latency),
      },
      () => {},
    );
  }

  /** Keys as the person, or the daemon, types them. */
  type(text: string): void {
    this.program?.input(text);
  }

  /** Whether something holds the keys: the box would refuse a message now. */
  isHeld(): boolean {
    return this.cli.fill('', 'append') === 'dialog';
  }

  attach(handlers: TerminalHandlers): HeldTerminalSession {
    return this.role.attach(handlers);
  }
}
