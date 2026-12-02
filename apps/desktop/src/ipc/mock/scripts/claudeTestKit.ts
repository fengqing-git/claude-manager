// Test support for the mock terminal's Claude Code: starts a plain `claude` on the mock as a
// terminal tab does, and reads its screen and its exit.
import { APP } from '../chats/tabTestKit';
import { ids } from '../fixtures';
import type { MockConnection } from '../index';

/**
 * Starts a `claude` on the mock. `screen` is all it has printed, `exitCode` what it exited with
 * (null while it runs), and `write` types into it.
 */
export function startClaude(
  connection: MockConnection,
  args: readonly string[],
  instance: string = ids.work,
  cwd: string = APP,
) {
  const decoder = new TextDecoder();
  let screen = '';
  let exitCode: number | null = null;
  const session = connection.client.attachTerminal(
    {
      instance,
      program: { claude: { args: [...args] } },
      cwd,
      tty: { cols: 100, rows: 30, term: 'xterm-256color' },
      env: { colorterm: 'truecolor', termProgram: 'ClaudeManager', termProgramVersion: '0.0.0' },
      origin: 'Claude Manager',
      clipboard: true,
    },
    {
      onEvent: (streamEvent) => {
        if ('exit' in streamEvent && 'code' in streamEvent.exit) exitCode = streamEvent.exit.code;
      },
      onData: (data) => {
        screen += decoder.decode(data);
      },
    },
  );
  return {
    screen: () => screen,
    exitCode: () => exitCode,
    write: (text: string) => session.write(text),
    close: () => session.close(),
  };
}
