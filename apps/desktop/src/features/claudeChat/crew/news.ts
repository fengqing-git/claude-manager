// News of a conversation's tasks, which the daemon types in: no words of the person's. Today's
// comes to 駕駛員 (`[Crew update]`); the collaboration before crews wrote `[Collaboration update]`.

const HEAD = /^\s*\[(?:Crew|Collaboration) update\]/;

export function isNews(text: string): boolean {
  return HEAD.test(text);
}

/** Lines written for Claude: where a member's words start and end, and what to do next. */
const FOR_CLAUDE = /^(?:<\/?data [\da-f]+>|Next: |News of this goal's tasks\.)/;
const FACTS_OPEN = '<task-updates>';
const FACTS_CLOSE = '</task-updates>';
/** A task's own id, which only tools name it by. */
const TASK_ID = / \(t[a-z0-9]{4,5}\)/g;

/** What it says to a person: without its head, facts for tools and notes to Claude. */
export function newsBody(text: string): string {
  const kept: string[] = [];
  let isFacts = false;
  for (const raw of text.replace(HEAD, '').split(/\r?\n/)) {
    const line = raw.trimEnd();
    if (line.startsWith('(Claude Manager:')) break;
    if (line.trim() === FACTS_OPEN) isFacts = true;
    else if (line.trim() === FACTS_CLOSE) isFacts = false;
    else if (!isFacts && !FOR_CLAUDE.test(line)) {
      kept.push(
        line
          .replace(/^> ?/, '')
          .replace(/^Task t[a-z0-9]{4} /, '')
          .replace(TASK_ID, ''),
      );
    }
  }
  return kept
    .join('\n')
    .replace(/\n{3,}/g, '\n\n')
    .replaceAll('＠', '@')
    .trim();
}
