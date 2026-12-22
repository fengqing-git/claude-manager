// The effort the session thinks at. The chat view's menu switches it with the CLI's own `/effort`,
// which sets it for the session from the next message on. The CLI's words say what it set, and every
// `/effort` it answers, typed in the terminal too, is told to the view.
import type { EngineInterface } from 'claude-code';
import { cutText, push } from './channel.ts';
import { printedIn, runPrinting } from './printed.ts';

const MAX_TEXT_CHARS = 300;
/**
 * "Set effort level to high (…)", "Effort level set to auto": the CLI's word on a level in force.
 * Any one lower-case word is a level: which ones a model has is the CLI's to say.
 */
const SET = /\b(?:Set effort level to|Effort level set to) ([a-z][a-z0-9_-]{0,19})(?![\w-])/;

/** The level the CLI says it set; null for any other words, a refusal among them. */
export function effortIn(text: string): string | null {
  return SET.exec(text)?.[1] ?? null;
}

/**
 * Runs `/effort <level>` for the view, which waits until the session is idle, and answers with the
 * level the CLI set (null when it set none) and its words.
 */
export async function switchEffort($: EngineInterface, requestId: string, level: string) {
  const text = (await runPrinting($, 'effort', level)).trim();
  push({ kind: 'effort', requestId, level: effortIn(text), text: cutText(text, MAX_TEXT_CHARS) });
}

/** A main-loop row the CLI appended: where it says it set a level, the view follows. */
export function notePrintedEffort(texts: readonly string[]) {
  for (const words of printedIn(texts)) {
    const level = effortIn(words);
    if (level) push({ kind: 'effort', requestId: null, level, text: '' });
  }
}
