// Claude Code's guess at the person's next prompt, shown dim in the terminal's empty box after a
// turn, goes to the view as well, so its own box can offer it. The CLI makes the guess (its
// prompt-suggestion setting decides whether it does); the plugin only tells what the box shows.
import type { On } from 'claude-code';
import { cutText, hasLink, push } from './channel.ts';

/** More than a next prompt needs: the view draws one line of it. */
const MAX_SUGGESTION_CHARS = 500;
/**
 * Stand-ins older CLIs sometimes showed for "no suggestion" (fixed by 2.1.329): a bare tag such
 * as `<signal type="empty" />`, or a phrase such as `_(no suggestion)_`.
 */
const PLACEHOLDER = /^(?:<[^<>]*>|_\([^()]*\)_)$/;

/** What the view is offered of a suggestion; null when there is nothing worth offering. */
export function suggestionText(text: string): string | null {
  const line = text.replace(/\s+/g, ' ').trim();
  if (line === '' || PLACEHOLDER.test(line)) return null;
  return cutText(line, MAX_SUGGESTION_CHARS);
}

export function registerSuggest(on: On) {
  on('prompt.suggest', async (_$, e, next) => {
    const shown = await next(e);
    if (!hasLink() || !shown.isShown) return shown;
    const text = suggestionText(e.text);
    if (text !== null) push({ kind: 'suggestion', text });
    return shown;
  });
}
