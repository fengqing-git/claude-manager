// What a slash command the view runs says. Claude Code files the words of `/model`, `/effort` and
// `/fast` as a row of the conversation and resolves the run with no text, so the words are taken from that row,
// which may reach this plugin just after the run.
import type { EngineInterface } from 'claude-code';

const PRINT_WAIT_MS = 1000;
const PRINT_POLL_MS = 50;
const PRINTED = /<local-command-stdout>([\s\S]*?)<\/local-command-stdout>/;

/** The words of the run in flight; one run at a time, so no row is taken for another's. */
let words: string[] | null = null;
let lane: Promise<unknown> = Promise.resolve();

/** What a command printed, from the text blocks of the row the CLI filed it as. */
export function printedIn(texts: readonly string[]): string[] {
  return texts.flatMap((text) => {
    const printed = PRINTED.exec(text)?.[1]?.trim();
    return printed ? [printed] : [];
  });
}

/** A main-loop row the CLI appended: a command's words, while one of the view's runs. */
export function notePrinted(texts: readonly string[]) {
  if (words) words.push(...printedIn(texts));
}

async function run($: EngineInterface, command: string, args: string): Promise<string> {
  const taken: string[] = [];
  words = taken;
  try {
    let text: string;
    try {
      text = (await $.command.run({ command, args })).text ?? '';
    } catch (error) {
      return String(error);
    }
    if (text.trim() !== '') return text;
    for (let waited = 0; taken.length === 0 && waited < PRINT_WAIT_MS; waited += PRINT_POLL_MS) {
      await $.clock.sleep(PRINT_POLL_MS);
    }
    return taken.join('\n');
  } finally {
    words = null;
  }
}

/** Runs `/<command> <args>` as the person would type it and answers with what the CLI said. */
export function runPrinting($: EngineInterface, command: string, args: string): Promise<string> {
  const ran = lane.then(() => run($, command, args));
  lane = ran.catch(() => {});
  return ran;
}
