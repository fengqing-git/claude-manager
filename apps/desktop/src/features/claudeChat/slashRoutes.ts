// The table is shared with the daemon, which sorts a phone's slash commands by it
// (`crates/cm-daemon/src/remote/api/slash_routes.json`).
import routes from '@slashRoutes';

/** What a slash command does here: answered by the view, or left to the terminal's own screen. */
export type SlashRoute = 'context' | 'model' | 'usage' | 'terminal' | 'pass';

type ViewRoute = Extract<SlashRoute, 'context' | 'model' | 'usage'>;

function isViewRoute(route: string): route is ViewRoute {
  return route === 'context' || route === 'model' || route === 'usage';
}

const IN_VIEW: ReadonlyMap<string, ViewRoute> = new Map(
  Object.entries(routes.inView).filter((entry): entry is [string, ViewRoute] =>
    isViewRoute(entry[1]),
  ),
);

/** These open a screen in the terminal and wait there, so showing the terminal is the answer. */
const TERMINAL_SCREENS: ReadonlySet<string> = new Set(routes.terminalScreens);

export function slashRoute(text: string): SlashRoute | null {
  const name = /^\/([^\s]+)/.exec(text)?.[1];
  if (!name) return null;
  return IN_VIEW.get(name) ?? (TERMINAL_SCREENS.has(name) ? 'terminal' : 'pass');
}

/**
 * The panel that answers what was typed; null when it is Claude Code's to carry out, as a command
 * with words after it (`/effort high`) or attachments is: a panel would drop them.
 */
export function panelFor(typed: string, isWithAttachments: boolean): 'model' | 'usage' | null {
  const route = isWithAttachments || /\s/.test(typed) ? null : slashRoute(typed);
  if (route === 'model') return 'model';
  return route === 'usage' || route === 'context' ? 'usage' : null;
}
