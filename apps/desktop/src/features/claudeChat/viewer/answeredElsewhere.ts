// An answer that came second: the card had been dealt with already, as a rule by another viewer. It
// then shows what became of it; where that is not what was pressed here, or what was written with
// it went nowhere, the person hears so at once.
import type { CardAnswer, CardState, ChatItem } from '@/gen/proto';
import { i18n } from '@/i18n';
import { showToast } from '@/ui/Toast';

const PRESSED = {
  allow: 'chat.allow',
  deny: 'chat.deny',
  approve: 'chat.planApproval.approve',
  keepPlanning: 'chat.planApproval.keepPlanning',
  start: 'subSession.card.start',
  skip: 'subSession.card.skip',
  skipQuestions: 'chat.question.skip',
} as const;

const MAX_ANSWER_CHARS = 60;

interface Said {
  /** The button pressed; null for an answer in words of its own. */
  pressed: keyof typeof PRESSED | null;
  /** What was picked or written with it. */
  words: string;
  /** Beyond a plain yes: the way to stop asking picked with it, by its index or for the session. */
  lasting?: number | 'session';
}

function saidIn(answer: CardAnswer): Said | null {
  switch (answer.kind) {
    case 'permission':
      if (answer.decision === 'unknown') return null;
      return {
        pressed: answer.decision === 'deny' ? 'deny' : 'allow',
        words: answer.note ?? '',
        lasting: answer.decision === 'allowSession' ? 'session' : answer.option,
      };
    case 'plan':
      if (answer.decision.kind === 'unknown') return null;
      return answer.decision.kind === 'approve'
        ? { pressed: 'approve', words: '' }
        : { pressed: 'keepPlanning', words: answer.decision.note };
    case 'question': {
      if (answer.isSkipped) return { pressed: 'skipQuestions', words: '' };
      const picked = answer.answers.flatMap(({ labels, other }) => [...labels, other ?? '']);
      return { pressed: null, words: picked.filter((each) => each !== '').join('、') };
    }
    case 'subSession':
      return { pressed: answer.isStarted ? 'start' : 'skip', words: '' };
    default:
      return null;
  }
}

function cut(answer: string): string {
  const characters = Array.from(answer);
  if (characters.length <= MAX_ANSWER_CHARS) return answer;
  return `${characters.slice(0, MAX_ANSWER_CHARS).join('')}…`;
}

function titleFor(given: CardAnswer, state: CardState | null): string | null {
  // This one is being carried out: a sub-session on its way, asked for twice as the line dropped.
  if (state?.state === 'pending') return null;
  // It waits for its answer there, which is where a press to answer it there meant it to go.
  if (state?.state === 'inTerminal') {
    return given.kind === 'terminal' ? null : i18n.t('chat.answerExpired');
  }
  const theirs = state?.state === 'answered' ? saidIn(state.answer) : null;
  if (!theirs || state?.state !== 'answered') return i18n.t('chat.answerNotUsed');
  const ours = saidIn(given);
  const label = state.label ?? '';
  const words = theirs.words || label;
  const isSame =
    ours?.pressed === theirs.pressed &&
    (ours.words === '' || ours.words === words) &&
    // Learned from the bridge's log, an answer has its words alone: they need not be others.
    (ours.lasting === undefined || ours.lasting === theirs.lasting || label !== '');
  if (isSame) return null;
  const answer = theirs.pressed ? i18n.t(PRESSED[theirs.pressed]) : words;
  return answer
    ? i18n.t('chat.answeredElsewhere', { answer: cut(answer) })
    : i18n.t('chat.answerNotUsed');
}

/** Says how `card` stood already when `given` came from here, unless it comes to the same. */
export function sayAnsweredBefore(given: CardAnswer, card: ChatItem): void {
  const title = titleFor(given, card.body.kind === 'card' ? card.body.state : null);
  if (title !== null) showToast({ title, tone: 'warn', leavesBoxFree: true });
}
