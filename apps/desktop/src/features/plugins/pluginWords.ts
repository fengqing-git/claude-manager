// A plugin's words as the daemon hands them to Claude (`plugins/said.rs`): marked as that plugin's,
// between boundaries of their own. Wherever such a message shows, it is the plugin's, never the
// person's.
import type { PluginActor } from '@/ipc/types';

/** Which plugin's words they are, in a whole line, then the words between their boundaries. */
const FROM_PLUGIN =
  /^\[Message from plugin “([^”\n]*)”, not from the person[^\n]*\]\n<<<plugin ([\da-f]+)>>>\n([\s\S]*?)\n<<<end \2>>>/;

const BEGINS = '[Message from plugin “';

/**
 * What a plugin said, without its marks, and the plugin, which they name by its name alone; null
 * for words of anyone else's.
 */
export function pluginWords(text: string): { plugin: PluginActor; text: string } | null {
  const found = FROM_PLUGIN.exec(text);
  if (!found) return null;
  return { plugin: { id: '', slug: '', name: found[1] ?? '' }, text: (found[3] ?? '').trim() };
}

/** Where a plugin's marked words that begin `text` end; 0 for words of anyone else's. */
export function pluginWordsEnd(text: string): number {
  return FROM_PLUGIN.exec(text)?.[0].length ?? 0;
}

/** Whether `text` begins as a plugin's marked words do, even cut short (a title, a first line). */
export function beginsAsPluginWords(text: string): boolean {
  return text.startsWith(BEGINS);
}
