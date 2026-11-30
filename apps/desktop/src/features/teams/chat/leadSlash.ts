// What a slash command typed to 監工 does on the 協作 page, whose conversation shows no terminal
// of its own. Commands that open a menu in the terminal would hold it where nobody sees: the ones
// the app answers itself show its own panel (`/mcp`, `/usage`, `/context`, `/cost`), the others go
// in with the terminal's sheet open, as a chat tab shows its terminal for them.
import { slashRoute } from '@/features/claudeChat/slashRoutes';

/** `panel`: the app's own panel for the conversation, nothing sent. */
export type LeadSlash = 'panel' | 'terminal' | 'send';

export function leadSlashOf(text: string): LeadSlash {
  const typed = text.trim();
  const route = slashRoute(typed);
  if (route === null || route === 'pass') return 'send';
  const hasArguments = /^\/\S+\s+\S/.test(typed);
  if (route === 'usage' || route === 'context') return 'panel';
  if (typed.startsWith('/mcp')) return hasArguments ? 'send' : 'panel';
  // `/model sonnet` switches outright; `/model` alone opens its picker.
  if (route === 'model') return hasArguments ? 'send' : 'terminal';
  return 'terminal';
}
