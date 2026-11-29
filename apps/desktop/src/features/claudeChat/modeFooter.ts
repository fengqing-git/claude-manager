import type { ChatMode } from './chatModel';

const FOOTERS: readonly [RegExp, ChatMode][] = [
  [/accept edits on/i, 'acceptEdits'],
  [/plan mode on/i, 'plan'],
  [/auto mode on/i, 'auto'],
  [/bypass permissions on/i, 'bypass'],
  [/manual mode on/i, 'default'],
  [/\? for shortcuts/i, 'default'],
];

/** The prompt box's lower edge: the footer is what comes after it. */
const RULE = /^\s*─{8,}\s*$/;

/**
 * Reads the CLI's permission mode from the footer under its prompt box. Null when no footer
 * says, such as while a menu or dialog takes its place.
 */
export function parseMode(screen: string): ChatMode | null {
  const lines = screen.split('\n');
  const rule = lines.findLastIndex((line) => RULE.test(line));
  const footer = lines.slice(rule + 1).join('\n');
  for (const [pattern, mode] of FOOTERS) if (pattern.test(footer)) return mode;
  return null;
}
