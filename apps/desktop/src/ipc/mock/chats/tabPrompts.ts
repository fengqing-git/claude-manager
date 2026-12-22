// Claude Code's prompt history as the preview's daemon keeps it (`chat.promptHistory`): what each
// account's folder was sent, after a few made-up prompts, newest first, a page at a time. A page
// counts from how many there were at the first, as the daemon's do.
import type { PromptHistoryPage, PromptHistoryQuery } from '@/gen/proto';
import { apiError, DaemonError } from '../../errors';

const DEPTH = 100;
const PAGE = 25;
const EARLIER = [
  'Explain what this project does',
  'Run the tests and fix what fails',
  'Summarize the last commit',
];

export class TabPrompts {
  /** Oldest first, by account and folder. */
  private readonly sent = new Map<string, string[]>();

  private of(instance: string, folder: string): string[] {
    const key = `${instance}\n${folder}`;
    let prompts = this.sent.get(key);
    if (!prompts) {
      prompts = [...EARLIER];
      this.sent.set(key, prompts);
    }
    return prompts;
  }

  add(instance: string, folder: string, text: string): void {
    if (text.trim() === '') return;
    this.of(instance, folder).push(text);
  }

  page({ instance, folder, after }: PromptHistoryQuery): PromptHistoryPage {
    const prompts = this.of(instance, folder);
    const [count, from] =
      after === undefined ? [prompts.length, 0] : after.split('.').map((part) => Number(part));
    if (
      count === undefined ||
      from === undefined ||
      !Number.isInteger(count) ||
      !Number.isInteger(from) ||
      count > prompts.length ||
      from < 0
    ) {
      throw new DaemonError(apiError('invalid_request', 'after is not valid'));
    }
    const newest = prompts.slice(0, count).reverse().slice(0, DEPTH);
    const page = newest.slice(from, from + PAGE);
    const walked = from + page.length;
    if (walked >= newest.length) return { prompts: page };
    return { prompts: page, next: `${count}.${walked}` };
  }
}
