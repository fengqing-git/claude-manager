// How a line says one command: its first line, without the folder it goes to first, and with what a
// script handed over on it says it is for. A pointer that rests on the line is told the whole.
import type { TFunction } from 'i18next';
import { closeUp } from '@/lib/quotes';
import type { ToolChild } from '../chatModel';
import { isCommand, isLeftRunning } from '../tools/hostCommand';
import { type About, type ShellRead, shellRead } from './shellRead';

export function field(input: unknown, key: string): string {
  const value =
    typeof input === 'object' && input !== null ? (input as Record<string, unknown>)[key] : '';
  return typeof value === 'string' ? value : '';
}

const read = new WeakMap<object, ShellRead>();

/** A command's words are read once: the same input stays with its call. */
export function shellOf({ input }: Pick<ToolChild, 'input'>): ShellRead {
  const known = typeof input === 'object' && input !== null ? read.get(input) : undefined;
  if (known) return known;
  const found = shellRead(field(input, 'command'));
  if (typeof input === 'object' && input !== null) read.set(input, found);
  return found;
}

/** A command that its line says only in part, whole; null for one told in Claude's own words. */
export function unsaidCommand(tool: ToolChild): string | null {
  if (!isCommand(tool)) return null;
  if (tool.tool === 'Bash' && field(tool.input, 'description').trim() !== '') return null;
  const command = field(tool.input, 'command').trim();
  return command === shellOf(tool).line ? null : command;
}

/** The daemon gives a command as its first line, up to so many characters (`one_line`). */
const MAX_LINE_CHARS = 200;

/**
 * What a command is called of which nothing but that line is here. One that was cut is told as far
 * as its words are whole, or as it stands: half a word is no name.
 */
export function commandName(line: string): string {
  if ([...line].length < MAX_LINE_CHARS) return shellRead(line).name || line;
  const { name, look, line: known } = shellRead(line.replace(/\s*\S*$/, ''));
  return look === null && name !== known ? `${name}…` : `${line}…`;
}

export type Stage = 'running' | 'started' | 'ran';

/** How far a command is by its own call, which for one in the background only says that it began. */
export function stageOf(tool: ToolChild, isLive: boolean): Stage {
  if (isLive) return 'running';
  return tool.tool === 'mcp__host__job_start' || isLeftRunning(tool) ? 'started' : 'ran';
}

/** A sentence about a command, by where it runs and how far it is. */
export function commandSentence(what: string, stage: Stage, onHost: boolean, t: TFunction): string {
  switch (stage) {
    case 'running':
      return onHost ? t('chat.runs.runningOnHost', { what }) : t('chat.live.run', { target: what });
    case 'started':
      return t(onHost ? 'chat.runs.startedOnHost' : 'chat.runs.started', { what });
    case 'ran':
      return onHost ? t('chat.runs.ranOnHost', { what }) : t('chat.done.run', { target: what });
  }
}

/** The same with what the command says it is for: 「執行了 python3（Count the lines）」. */
export function aboutSentence(
  { by: name, words: about }: About,
  stage: Stage,
  onHost: boolean,
  t: TFunction,
): string {
  const what = t('chat.runs.about', { name, about });
  return closeUp(commandSentence(what, stage, onHost, t), what);
}

/** One command in a line of its own; '' for a call that brought none. */
export function commandTitle(tool: ToolChild, stage: Stage, onHost: boolean, t: TFunction): string {
  const { line, about } = shellOf(tool);
  if (about) return aboutSentence(about, stage, onHost, t);
  return line && commandSentence(line, stage, onHost, t);
}
