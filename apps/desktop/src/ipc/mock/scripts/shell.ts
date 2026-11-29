// A tiny bash look-alike for shell tabs in the mock: prompt, line editing, history,
// and a handful of commands. Output text is program output, not interface copy.
import { baseName, tildePath } from '@/lib/paths';
import { BLUE, BRIGHT_BLUE, BRIGHT_GREEN, CLEAR_SCREEN, displayWidth, RESET } from './ansi';
import type { ProgramContext, ScriptProgram } from './program';

const NEWLINE = '\r\n';

const LISTINGS: Record<string, string[]> = {
  app: ['README.md', 'node_modules/', 'package.json', 'src/', 'tests/', 'tsconfig.json'],
  website: ['astro.config.mjs', 'package.json', 'public/', 'src/'],
  notes: ['2026-10.md', 'ideas.md', 'reading-list.md'],
};

export function createShellProgram(context: ProgramContext): ScriptProgram {
  let line = '';
  let disposed = false;
  const history: string[] = [];
  let historyIndex = 0;
  const user = context.login?.user ?? 'zoe';
  const host = context.account.command;
  const where = () =>
    context.login && context.cwd === context.login.home ? '~' : tildePath(context.cwd);

  const write = (text: string) => {
    if (!disposed) context.write(text);
  };
  const prompt = () =>
    write(`${BRIGHT_GREEN}${user}@${host}${RESET}:${BRIGHT_BLUE}${where()}${RESET}$ `);

  /** What a command prints, or null when it prints nothing. */
  function output(command: string, args: string[]): string[] | null {
    switch (command) {
      case '':
        return null;
      case 'pwd':
        return [context.cwd];
      case 'whoami':
        return [user];
      case 'hostname':
        return [host];
      case 'uname':
        return [
          args.includes('-a')
            ? `Linux ${host} 6.12.48+deb13-arm64 #1 SMP Debian 6.12.48-1 aarch64 GNU/Linux`
            : 'Linux',
        ];
      case 'date':
        return [new Date().toString()];
      case 'echo':
        return [args.join(' ')];
      case 'ls': {
        const entries = LISTINGS[baseName(context.cwd)] ?? ['README.md'];
        return [
          entries
            .map((entry) => (entry.endsWith('/') ? `${BLUE}${entry.slice(0, -1)}${RESET}` : entry))
            .join('  '),
        ];
      }
      case 'curl':
        return args.some((arg) => arg.includes('ifconfig.me'))
          ? [context.account.exitIp ?? '203.0.113.7']
          : ['curl: try "curl -s https://ifconfig.me"'];
      case 'claude':
        return [
          args.includes('--version')
            ? '2.1.40 (Claude Code)'
            : 'Use a Claude tab to run Claude Code here.',
        ];
      case 'cat':
        return args[0] === '/etc/os-release'
          ? [
              'PRETTY_NAME="Debian GNU/Linux 13 (trixie)"',
              'NAME="Debian GNU/Linux"',
              'VERSION_ID="13"',
            ]
          : [`cat: ${args[0] ?? ''}: No such file or directory`];
      default:
        return [`bash: ${command}: command not found`];
    }
  }

  function run(commandLine: string): void {
    const [command = '', ...args] = commandLine.trim().split(/\s+/);
    if (command === 'clear') {
      write(CLEAR_SCREEN);
      return;
    }
    if (command === 'exit') {
      context.exit(Number(args[0] ?? 0) || 0);
      return;
    }
    const rows = output(command, args);
    if (rows) write(rows.join(NEWLINE) + NEWLINE);
  }

  function replaceLine(next: string): void {
    write('\b \b'.repeat(displayWidth(line)));
    line = next;
    write(line);
  }

  function key(input: string): void {
    switch (input) {
      case '\r': {
        write(NEWLINE);
        const commandLine = line;
        line = '';
        if (commandLine.trim()) history.push(commandLine);
        historyIndex = history.length;
        run(commandLine);
        if (!disposed && commandLine.trim() !== 'exit') prompt();
        return;
      }
      case '\x7f':
      case '\b':
        if (line.length > 0) {
          const characters = [...line];
          const removed = characters.pop() ?? '';
          line = characters.join('');
          write('\b \b'.repeat(displayWidth(removed)));
        }
        return;
      case '\x03':
        write(`^C${NEWLINE}`);
        line = '';
        prompt();
        return;
      case '\x04':
        if (line.length === 0) {
          write(`exit${NEWLINE}`);
          context.exit(0);
        }
        return;
      case '\x0c':
        write(CLEAR_SCREEN);
        prompt();
        write(line);
        return;
      case '\x15':
        replaceLine('');
        return;
      case '\x1b[A':
        if (historyIndex > 0) {
          historyIndex -= 1;
          replaceLine(history[historyIndex] ?? '');
        }
        return;
      case '\x1b[B':
        if (historyIndex < history.length) {
          historyIndex += 1;
          replaceLine(history[historyIndex] ?? '');
        }
        return;
      default: {
        if (input.startsWith('\x1b')) return;
        const printable = [...input].filter((character) => character >= ' ').join('');
        line += printable;
        write(printable);
      }
    }
  }

  return {
    start() {
      write(
        context.login?.banner ?? `Linux ${host} 6.12.48+deb13-arm64 aarch64${NEWLINE}${NEWLINE}`,
      );
      prompt();
    },
    input(text) {
      if (disposed) return;
      if (text.startsWith('\x1b') || text.length === 1) {
        key(text);
        return;
      }
      for (const character of text) key(character);
    },
    resize() {},
    dispose() {
      disposed = true;
    },
  };
}
