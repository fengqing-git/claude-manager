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
/** These do so only with nothing after the name: `/export notes.md` writes the file at once. */
const TERMINAL_SCREENS_ALONE: ReadonlySet<string> = new Set(routes.terminalScreensAlone);
/**
 * Other names of such screens, and the screen each opens. A command of the person's own may well
 * have one: Claude Code lists none of its own by them, so one it lists is theirs, and comes first.
 */
const OTHER_NAMES: ReadonlyMap<string, string> = new Map([
  ['allowed-tools', 'permissions'],
  ['android', 'mobile'],
  ['bashes', 'tasks'],
  ['checkpoint', 'rewind'],
  ['continue', 'resume'],
  ['ios', 'mobile'],
  ['marketplace', 'plugin'],
  ['plugins', 'plugin'],
  ['share', 'feedback'],
  ['stats', 'settings'],
  ['tp', 'teleport'],
  ['undo', 'rewind'],
]);

/** The view answers this one typed alone; with words after it Claude Code opens its own screen. */
const SCREEN_WITH_WORDS = 'usage';

/** Claude Code reads a name in any case. `listed`: the commands it says the conversation has. */
export function slashRoute(
  text: string,
  listed: readonly { name: string }[] = [],
): SlashRoute | null {
  const [, typed, words = ''] = /^\/(\S+)([\s\S]*)/.exec(text) ?? [];
  if (!typed) return null;
  const given = typed.toLowerCase();
  const isOwn = listed.some((item) => item.name.toLowerCase() === given);
  const name = (isOwn ? null : OTHER_NAMES.get(given)) ?? given;
  const isAlone = words.trim() === '';
  const view = IN_VIEW.get(name);
  if (view) return isAlone || name !== SCREEN_WITH_WORDS ? view : 'terminal';
  const opensAlone = isAlone && TERMINAL_SCREENS_ALONE.has(name);
  return opensAlone || TERMINAL_SCREENS.has(name) ? 'terminal' : 'pass';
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
