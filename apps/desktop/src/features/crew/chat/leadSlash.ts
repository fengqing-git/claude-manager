// What a slash command typed to 駕駛員 does on the 協作 page, whose conversation has its terminal
// behind a switch. Commands that open a menu in the terminal would hold it where nobody sees: the ones
// the app answers itself show its own panel (`/mcp`, `/usage`, `/context`, `/cost`), the others go
// in with the terminal showing, as a chat tab shows its terminal for them.
import { slashRoute } from '@/features/claudeChat/slashRoutes';

/** `panel`: the app's own panel for the conversation, nothing sent. */
export type LeadSlash = 'panel' | 'terminal' | 'send';

/**
 * Whether Claude Code would take the text for a command: `/` and a name. What opens with a path is
 * words, for the daemon too (`is_slash_command`).
 */
export function isCommand(text: string): boolean {
  return /^\s*\/[^\s/]*(\s|$)/.test(text);
}

export function leadSlashOf(text: string): LeadSlash {
  const typed = text.trim();
  // With words after it `/usage` opens a screen in the terminal, which would hold it all the same.
  const [command = ''] = typed.split(/\s/, 1);
  const own = slashRoute(command);
  if (own === 'usage' || own === 'context') return 'panel';
  const route = slashRoute(typed);
  if (route === null || route === 'pass') return 'send';
  const hasArguments = /^\/\S+\s+\S/.test(typed);
  if (typed.startsWith('/mcp')) return hasArguments ? 'send' : 'panel';
  // `/model sonnet` switches outright; `/model` alone opens its picker.
  if (route === 'model') return hasArguments ? 'send' : 'terminal';
  return 'terminal';
}
