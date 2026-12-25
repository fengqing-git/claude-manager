// How the daemon gives a member the answer to what it asked (`crew/prompt.rs`, `answer`): a line
// that says whose answer it is and to which question, then the answer. The question stands on that
// line whatever it held, so the first line break ends it. All of it is known, or none: words that
// only look like it are someone's, and stay as they came.
import type { TeamSpeaker } from '@/ipc/types';

/** Words that answer what the member asked. */
export interface Answered {
  /** As the line has it: the daemon cuts a long one short. */
  question: string;
  /** The answer alone. */
  text: string;
}

/** What begins the line, by whose answer it is. */
const BEGINS: Partial<Record<TeamSpeaker, readonly string[]>> = {
  user: ['Answer from the person to your question “'],
  // The second from before the role was renamed, as earlier transcripts hold it.
  leader: ['Answer from the pilot to your question “', 'Answer from the lead to your question “'],
};
const ENDS = '”:';

/** `text`, which came as `from`'s words, apart from the line that says what it answers; or null. */
export function answeredWords(text: string, from: TeamSpeaker): Answered | null {
  const words = text.trim();
  const end = words.indexOf('\n');
  const line = end < 0 ? '' : words.slice(0, end);
  const begins = BEGINS[from]?.find((known) => line.startsWith(known));
  if (begins === undefined || !line.endsWith(ENDS)) return null;
  const question = line.slice(begins.length, -ENDS.length);
  return question.trim() === '' ? null : { question, text: words.slice(end).trim() };
}
