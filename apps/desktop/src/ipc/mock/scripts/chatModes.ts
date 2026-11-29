// What the scripted bridge plays of the plugin's fast mode and output styles: the CLI's answers to
// the `/fast` and `/output-style` the view runs, the styles `/config` offers, and the same
// commands typed in the terminal, which the plugin reports as well.
import type { MockChatSwitches } from '../chatSwitches';
import type { MockCli, MockCliSession } from '../cli';
import { isPlainName, isRequestId } from './wireChecks';

/** The styles Claude Code has built in, by the names `/config` gives them. */
export const BUILT_IN_STYLES = ['default', 'Proactive', 'Concise', 'Explanatory', 'Learning'];
/** A style of the person's own, in `~/.claude/output-styles`. */
export const OWN_STYLE = 'Diagrams first';
/** How long a command the plugin runs takes to come back. */
const ANSWER_MS = 300;
const MAX_STYLE_CHARS = 100;
export const FAST_REFUSAL = 'Fast mode requires usage credits';
const LOCKED = 'Output style is managed by your organization.';

export interface ModesCommand {
  type: string;
  requestId?: unknown;
  isOn?: unknown;
  name?: unknown;
}

export function createChatModes(session: {
  event(value: unknown): void;
  schedule(milliseconds: number, task: () => void): void;
  /** The account's command, whose user settings hold fast mode. */
  account: string;
  /** Where the session is: the folder whose settings hold its output style. */
  cwd(): string;
  cli: MockCli;
  claude: MockCliSession;
  switches: MockChatSwitches;
}) {
  const { event, account, cli, switches } = session;
  /** Whether the view asked for the modes: it hears of changes only from then on. */
  let isRead = false;

  const styles = () =>
    switches.current.outputStyles === 'partial' ? BUILT_IN_STYLES : [...BUILT_IN_STYLES, OWN_STYLE];
  const offered = (name: string) =>
    styles().find((style) => style.toLowerCase() === name.trim().toLowerCase()) ?? null;
  const modes = () => ({
    kind: 'modes',
    fast: cli.isFast(account),
    outputStyle: cli.outputStyle(session.cwd()),
    outputStyles: styles(),
    isStyleListComplete: switches.current.outputStyles !== 'partial',
    isStyleLocked: switches.current.outputStyles === 'locked',
  });

  /** `/fast on|off`, or a toggle without one: what the CLI prints, and the setting after it. */
  const runFast = (asked: boolean | null): { text: string; setting: boolean } => {
    const isOn = asked ?? !cli.isFast(account);
    const { fastMode } = switches.current;
    // Only turning it on needs usage credits.
    if (fastMode === 'refused' && isOn) return { text: FAST_REFUSAL, setting: cli.isFast(account) };
    cli.setFast(account, isOn);
    return { text: fastMode === 'silent' ? '' : `Fast mode ${isOn ? 'ON' : 'OFF'}`, setting: isOn };
  };

  /** `/output-style <name>`: the style in force after it, and what the CLI prints. */
  const runStyle = (asked: string): { current: string | null; text: string } => {
    const folder = session.cwd();
    const before = cli.outputStyle(folder);
    if (switches.current.outputStyles === 'locked') return { current: before, text: LOCKED };
    const name = offered(asked);
    if (name === null) return { current: before, text: `Unknown output style: ${asked}` };
    const current = name === 'default' ? null : name;
    cli.setOutputStyle(folder, current);
    return { current, text: `Set output style to ${name}` };
  };

  /**
   * A slash command entered at the terminal, reported as the plugin's `command.run` hook does.
   * Returns what the CLI prints, '' for nothing, null for a command this module does not know.
   */
  const typed = (line: string): string | null => {
    const [command = '', ...rest] = line.split(/\s+/);
    const args = rest.join(' ');
    if (command === '/fast') {
      const asked = args === 'on' ? true : args === 'off' ? false : null;
      const { text, setting } = runFast(asked);
      event({ kind: 'fast', requestId: null, isOn: asked, text, setting });
      return text;
    }
    if (command === '/output-style') {
      if (args === '') return `Output styles: ${styles().join(', ')}`;
      const { text } = runStyle(args);
      event(modes());
      return text;
    }
    if (command === '/config') {
      event(modes());
      const style = cli.outputStyle(session.cwd()) ?? 'default';
      return `Output style: ${style} (the mock’s stand-in for the settings panel)`;
    }
    return null;
  };

  const stopTyped = session.claude.onCommand(typed);
  // The developer page changes what the CLI offers: an open tab hears of it at once.
  const stopSwitches = switches.onChange(() => {
    if (isRead) event(modes());
  });

  return {
    /** Answers `read_modes`, `set_fast` and `set_output_style`; false for anything else. */
    answer(command: ModesCommand): boolean {
      const { type, requestId } = command;
      if (type === 'read_modes') {
        isRead = true;
        event(modes());
        return true;
      }
      if (type === 'set_fast') {
        const { isOn } = command;
        if (!isRequestId(requestId) || typeof isOn !== 'boolean') return true;
        session.schedule(ANSWER_MS, () =>
          event({ kind: 'fast', requestId, isOn, ...runFast(isOn) }),
        );
        return true;
      }
      if (type === 'set_output_style') {
        const { name } = command;
        if (!isRequestId(requestId) || !isPlainName(name, MAX_STYLE_CHARS)) return true;
        session.schedule(ANSWER_MS, () => {
          const { current, text } = runStyle(name);
          event(modes());
          event({ kind: 'output_style', requestId, name, current, text });
        });
        return true;
      }
      return false;
    },

    dispose(): void {
      stopTyped();
      stopSwitches();
    },
  };
}
