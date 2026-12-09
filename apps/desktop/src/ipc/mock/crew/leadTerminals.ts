// The terminals the 駕駛員 conversations run in, in the preview: each its own scripted Claude Code
// (`chats/claudeTerminal.ts`) behind a chat host no account lists, which the 協作 page watches
// with `chatHost.attach`. What the conversation types goes in through the same box, so a menu
// open there holds it as it would.
import type { HeldTerminalSession, TerminalHandlers } from '../../client';
import { ClaudeOpener } from '../chats/claudeTerminal';
import { MockCliSession } from '../cli';
import { HOME } from '../fixtures';
import { HeldRole } from '../heldRole';
import type { MockRuntime } from '../runtime';

const SIZE = { cols: 96, rows: 28 };

/** The chat host the daemon would make for the conversation `session`. */
export function leadHostOf(session: string): string {
  return `lead-host-${session.slice(-8)}`;
}

export class LeadTerminal {
  readonly role: HeldRole;
  readonly cli = new MockCliSession();
  private readonly claude: ClaudeOpener;

  constructor(runtime: MockRuntime, account: string) {
    this.claude = new ClaudeOpener(runtime, {
      account: { name: account, command: 'claude', email: null, proxyName: null, exitIp: null },
      cwd: `${HOME}/Developer/claude-manager`,
      cli: this.cli,
      columns: SIZE.cols,
    });
    this.role = new HeldRole(
      'terminal',
      SIZE,
      this.claude.open,
      {
        later: (milliseconds, task) => void runtime.schedule(milliseconds, task),
        latency: () => Math.max(40, runtime.options.latency),
      },
      () => {},
    );
  }

  /** Keys as the person, or the daemon, types them. */
  type(text: string): void {
    this.claude.type(text);
  }

  /** Whether something holds the keys: the box would refuse a message now. */
  isHeld(): boolean {
    return this.cli.fill('', 'append') === 'dialog';
  }

  attach(handlers: TerminalHandlers): HeldTerminalSession {
    return this.role.attach(handlers);
  }
}
