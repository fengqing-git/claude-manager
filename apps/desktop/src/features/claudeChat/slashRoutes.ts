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
