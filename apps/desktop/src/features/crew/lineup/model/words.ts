// The words a member card says: its one line, and the sentence a screen reader hears.
import type { TFunction } from 'i18next';
import type { CrewMember } from '@/ipc/types';
import { spacedName, tightenPunctuation } from '@/lib/quotes';
import { conditionWords } from '../../model/waitDetails';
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

/** 「+1」 for a second one, nothing for none. */
const moreWords = (t: TFunction, more: number) =>
  more > 0 ? [t('crewLineup.line.more', { count: more })] : [];

const extraOf = (parts: readonly string[]) =>
  parts.length > 0 ? { extra: parts.join(' · ') } : {};

/** Names joined as the language lists them: 「Gemini、Flash」, "Gemini and Flash". */
export type ListWords = (items: readonly string[]) => string;

/** Only the model family its new tasks run in rests: 「Claude/GPT 模型休息到 15:30，Gemini 照常」. */
export function familyRestWords(
  t: TFunction,
  family: { name: string; others: readonly string[] },
  until: string | undefined,
  clock: Clock,
  list: ListWords,
): string {
  const name = spacedName(family.name);
  const rest =
    until === undefined
      ? t('crewLineup.line.familyResting', { family: name })
      : t('crewLineup.line.familyRestingUntil', { family: name, time: clock(until) });
  const others =
    family.others.length > 0
      ? t('crewLineup.line.familyOthers', { others: spacedName(list(family.others)) })
      : t('crewLineup.line.familyOthersPlain');
  return tightenPunctuation([rest, others].join(t('crewLineup.join')));
}

export function lineWords(t: TFunction, look: CardLook, clock: Clock, list: ListWords): LineWords {
  const { line, waiting } = look;
  const held = waiting > 0 ? { extra: t('crewLineup.line.waiting', { count: waiting }) } : {};
  switch (line.kind) {
    case 'doing': {
      const queue = line.buildQueue;
      return {
        text: line.title,
        ...extraOf([
          ...(queue === undefined ? [] : [t('crewRail.flags.queue', { position: queue })]),
          ...moreWords(t, line.more),
        ]),
        tone: 'live',
      };
    }
    case 'asking':
      return { text: t('crew.state.asking'), tone: 'you' };
    case 'approval':
      return { text: t('crewRail.question.lead.command'), tone: 'quiet' };
    case 'condition':
      return {
        text: conditionWords(line.condition, clock, t),
        ...extraOf(moreWords(t, line.more)),
        tone: 'quiet',
      };
    case 'resting':
      return {
        text: line.family
          ? familyRestWords(t, line.family, line.until, clock, list)
          : restWords(t, line.until, clock),
        ...held,
        tone: 'rest',
      };
    case 'held':
      return {
        text: heldWords(t, undefined, line.by),
        ...(line.running > 0
          ? { extra: t('crewLineup.line.stillRunning', { count: line.running }) }
          : {}),
        tone: 'quiet',
      };
    case 'problem':
      return {
        text: problemWords(t, line.problem, undefined, line.trouble),
        ...held,
        tone: problemTone(line.problem),
      };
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
