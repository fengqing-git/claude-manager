// The words a member card says: its one line, and the sentence a screen reader hears.
import type { TFunction } from 'i18next';
import type { CrewMember } from '@/ipc/types';
import {
  type Clock,
  heldWords,
  problemTone,
  problemWords,
  restWords,
  type StateWords,
} from '../../model/words';
import type { CardLook } from './cards';

export interface LineWords extends StateWords {
  /** Never shortened, as 「+1」 for a second task. */
  extra?: string;
}

export function lineWords(t: TFunction, look: CardLook, clock: Clock): LineWords {
  const { line, waiting } = look;
  const held = waiting > 0 ? { extra: t('crewLineup.line.waiting', { count: waiting }) } : {};
  switch (line.kind) {
    case 'doing':
      return {
        text: line.title,
        ...(line.more > 0 ? { extra: t('crewLineup.line.more', { count: line.more }) } : {}),
        tone: 'live',
      };
    case 'asking':
      return { text: t('crew.state.asking'), tone: 'you' };
    case 'resting':
      return { text: restWords(t, line.until, clock), ...held, tone: 'rest' };
    case 'held':
      return {
        text: heldWords(t),
        ...(line.running > 0
          ? { extra: t('crewLineup.line.stillRunning', { count: line.running }) }
          : {}),
        tone: 'quiet',
      };
    case 'problem':
      return { text: problemWords(t, line.problem), ...held, tone: problemTone(line.problem) };
    case 'ready':
      return { text: t('crew.state.ready'), tone: 'quiet' };
    case 'unknown':
      return { text: '', tone: 'quiet' };
  }
}

/** The whole card as one sentence. */
export function cardSentence(
  t: TFunction,
  member: CrewMember,
  look: CardLook,
  line: LineWords,
  quota: readonly string[],
): string {
  return [
    t(member.isLead ? 'crewLineup.card.leadLabel' : 'crewLineup.card.label', {
      name: member.name,
      worker: member.workerName,
    }),
    line.text,
    line.extra ?? '',
    t('crewLineup.card.seats', { running: look.running, seats: look.seats }),
    ...quota,
  ]
    .filter((part) => part !== '')
    .join(t('crewLineup.join'));
}
