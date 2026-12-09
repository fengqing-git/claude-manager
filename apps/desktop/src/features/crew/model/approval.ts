// A member's command and who decides it (docs/crew.md〈指令核准〉).
import type { CrewQuestion } from '@/ipc/types';

/** How long a command put to 駕駛員 waits before it is the person's too (the daemon's). */
export const LEAD_DECIDES_MINUTES = 10;

/** The person's to decide: asked of them, or passed on with 駕駛員's advice or for want of it. */
export function isForPerson(question: Pick<CrewQuestion, 'to' | 'passedOn'>): boolean {
  return question.to === 'you' || question.passedOn !== undefined;
}
