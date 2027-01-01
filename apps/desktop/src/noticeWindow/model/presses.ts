import type { DeskNotice } from '@/ipc/types';
import { commandParts } from '@/ui/commandText';

// Which buttons stand under a notice. A yes is the one that can do harm, so it is offered only
// when everything speaks for it: the daemon allows it here, all of what is asked shows, and
// nobody else is at this computer. In every other case its place leads to the app.

export type Yes = 'allow' | 'startPlan' | 'startSession' | 'merge' | 'handIn';
export type Way = 'open' | 'openWhole' | 'openChat' | 'signIn';
export type Press = Yes | Way | 'deny' | 'keepPlanning' | 'skipSession' | 'gotIt';
/** What may be typed: the answer itself, or words along with one. */
export type Field = 'own' | 'reason' | 'change' | 'reply';

export interface Presses {
  field: Field | null;
  /** From the quietest to the one expected. */
  presses: readonly Press[];
}

export interface Sight {
  /** Someone else operates this computer. */
  isOperated: boolean;
  /** Nothing of the card is out of sight. */
  isWhole: boolean;
}

const YES: ReadonlySet<Press> = new Set<Press>([
  'allow',
  'startPlan',
  'startSession',
  'merge',
  'handIn',
]);

export function isYes(press: Press): press is Yes {
  return YES.has(press);
}

export function isWay(press: Press): press is Way {
  return ['open', 'openWhole', 'openChat', 'signIn'].includes(press);
}

/** Whether what is asked is only the start of it. */
export function isCut({ body }: DeskNotice): boolean {
  return 'isCut' in body && body.isCut === true;
}

/** Whether it holds anything that shows as nothing, whatever the daemon made of it. */
function hidesSomething({ body }: DeskNotice): boolean {
  const texts = [
    'text' in body ? body.text : undefined,
    'title' in body ? body.title : undefined,
    body.kind === 'approval' ? body.why : undefined,
  ];
  return texts.some((text) => commandParts(text ?? '').some((part) => part.isHidden));
}

export function mayAllow(notice: DeskNotice, { isOperated, isWhole }: Sight): boolean {
  return (
    notice.canAllow === true &&
    notice.answer !== undefined &&
    notice.openFor === undefined &&
    !isOperated &&
    isWhole &&
    !isCut(notice) &&
    !hidesSomething(notice)
  );
}

/** Where the yes would stand, when it may not. */
function wayOf(notice: DeskNotice, { isWhole }: Sight): Way {
  const { openFor } = notice;
  const isUnread = !isWhole || isCut(notice);
  const isMore =
    openFor === 'tooLong' || openFor === 'hiddenCharacters' || openFor === 'writesFiles';
  return isUnread || isMore || hidesSomething(notice) ? 'openWhole' : 'open';
}

export function pressesOf(notice: DeskNotice, sight: Sight): Presses {
  const { body, answer } = notice;
  const yes = (press: Yes): Press => (mayAllow(notice, sight) ? press : wayOf(notice, sight));
  switch (body.kind) {
    case 'question':
      return answer ? { field: 'own', presses: [] } : { field: null, presses: ['open'] };
    case 'approval':
      if (!answer) return { field: null, presses: [wayOf(notice, sight)] };
      return { field: 'reason', presses: ['deny', yes('allow')] };
    case 'plan':
      if (!answer) return { field: null, presses: [wayOf(notice, sight)] };
      return { field: 'change', presses: ['keepPlanning', yes('startPlan')] };
    case 'subSession':
      if (!answer) return { field: null, presses: [wayOf(notice, sight)] };
      return { field: null, presses: ['skipSession', yes('startSession')] };
    case 'merge':
    case 'handIn': {
      const press = yes(body.kind);
      return { field: null, presses: isYes(press) ? ['open', press] : [press] };
    }
    case 'report':
      if (answer?.kind === 'crewAsk') return { field: 'reply', presses: ['gotIt'] };
      return { field: answer ? 'reply' : null, presses: ['open'] };
    case 'chatFinished':
    case 'leadReplied':
    case 'goalFinished':
      return { field: answer ? 'reply' : null, presses: ['open'] };
    case 'chatFailed':
      return { field: answer ? 'reply' : null, presses: ['openChat'] };
    case 'signInNeeded':
      return { field: null, presses: ['signIn'] };
    case 'waits':
      // Only told, such as a new goal: having read it is all there is to it.
      return { field: null, presses: answer?.kind === 'crewAsk' ? ['gotIt', 'open'] : ['open'] };
    case 'terminal':
    case 'providerStopped':
    case 'memberDown':
    case 'diskMoved':
    case 'diskNotMoved':
    case 'diskNotStarted':
      return { field: null, presses: ['open'] };
    case 'hidden':
      return { field: null, presses: notice.group === 'needsYou' ? ['open'] : [] };
    default:
      return { field: null, presses: [] };
  }
}
