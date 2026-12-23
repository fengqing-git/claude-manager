// What a tool other than the shell may do, told by its name alone: `delete_file` deletes, `ask`
// waits for somebody. Those keep a line of their own; any other tool shares one with itself.
import { pastTeamTool } from '../crew/pastTeam';
import type { ShellRisk } from './shellTables';

const words = (...given: string[]) => new Set(given);

const DELETES = words(
  ...['delete', 'remove', 'destroy', 'drop', 'purge', 'uninstall', 'erase', 'trash', 'unlink'],
  ...['truncate', 'wipe', 'rm', 'prune', 'unpublish'],
);
const PUBLISHES = words(
  ...['publish', 'push', 'merge', 'commit', 'release', 'deploy', 'submit', 'ship', 'land'],
);
const DECIDES = words(
  ...['stop', 'kill', 'cancel', 'terminate', 'quit', 'close', 'signal', 'shutdown', 'restart'],
  ...['abort', 'ask', 'approve', 'reject', 'deny'],
);
/** They change files or settings in a way only what they were given tells. */
const CHANGES = words(
  ...['write', 'edit', 'move', 'rename', 'overwrite', 'replace', 'restore', 'reset', 'clear'],
  ...['revert', 'rollback', 'execute', 'exec', 'eval', 'unload', 'send', 'reply', 'post'],
);

/** The last part of an MCP tool's name, or a tool's own, as its words. */
function wordsOf(tool: string): string[] {
  const own = tool.split('__').at(-1) ?? tool;
  return own
    .replace(/([a-z])([A-Z])/g, '$1 $2')
    .toLowerCase()
    .split(/[^a-z]+/);
}

export function toolRisk(tool: string): ShellRisk | null {
  if (pastTeamTool(tool) !== null) return null;
  const said = wordsOf(tool);
  const says = (known: ReadonlySet<string>) => said.some((word) => known.has(word));
  if (says(DELETES)) return 'delete';
  if (says(PUBLISHES)) return 'publish';
  if (says(DECIDES)) return 'decides';
  return says(CHANGES) ? 'unsure' : null;
}
