// A switch of sub-sessions as one line of plain words, never saying more than was done: 「把 9 段子對話
// 中的 7 段換成 Opus 5.6 · Extra，2 段等這一輪做完」. The tool's own name and its input are never shown.
import type { TFunction } from 'i18next';
import { spacedName, tightenPunctuation } from '@/lib/quotes';
import type { ToolChild } from '../chatModel';
import { effortName, type ModelChoice, modelLabel, NO_ROWS } from '../modelCatalog';
import {
  type Came,
  cameOf,
  hasSwitchedNone,
  isSwitchCutShort,
  isSwitchRefused,
  isSwitchUnanswered,
  type SwitchedSession,
  switchAsk,
  switchedSessions,
  switchRefusal,
} from './switchCall';

/** What the line's words leave open, or did not get done. */
export interface TailPart {
  /** What parts it from the words before it: 「，」. */
  join: string;
  text: string;
  isBad: boolean;
}

export interface SwitchTitle {
  title: string;
  /** Goes on where the title ends; it stays in sight where the title is cut short. */
  tail: readonly TailPart[];
}

/** The answer's word for a model's long context, which the app names no model by. */
const LONG_CONTEXT = / \(\w+ context\)$/;

/** What they were to go on with: 「Opus 5.6 · Extra」, 「Opus 5.6」, 「Extra 思考強度」. */
function targetOf(model: string, effort: string, t: TFunction): string {
  if (!effort) return model;
  const level = effortName(effort, t);
  return model ? `${model} · ${level}` : t('subSession.switch.effort', { effort: level });
}

/** `models`: what the conversation offers, to name the model by until the answer names it. */
export function switchTitle(
  item: ToolChild,
  isLive: boolean,
  t: TFunction,
  models: readonly ModelChoice[] = NO_ROWS,
): SwitchTitle {
  const asked = switchAsk(item.input);
  const rows = switchedSessions(item) ?? [];
  const many = (...came: Came[]) => rows.filter((row) => came.includes(cameOf(row))).length;
  // No one of them runs at the effort: the words then name the model alone.
  const isModelOnly =
    asked.model !== '' && many('modelOnly') > 0 && many('switched', 'already', 'waiting') === 0;

  // A row may tell as well of what an earlier call asked for: only what this one did counts.
  const named = (part: 'model' | 'effort') => rows.find((row) => row[part])?.[part]?.name;
  const model =
    asked.model && (named('model') ?? modelLabel(asked.model, models)).replace(LONG_CONTEXT, '');
  const effort = asked.effort && (named('effort') ?? asked.effort);
  const to = targetOf(model, isModelOnly ? '' : effort, t);
  if (!to) return { title: t('subSession.switch.title.bare'), tail: [] };

  const say = (
    key: 'live' | 'asked' | 'done' | 'some' | 'later' | 'same' | 'none',
    count: number,
    done = count,
  ) => tightenPunctuation(t(`subSession.switch.title.${key}`, { count, done, to: spacedName(to) }));
  if (isLive || item.state === 'running') return { title: say('live', asked.count), tail: [] };
  if (rows.length === 0) {
    return { title: say(isSwitchRefused(item) ? 'none' : 'asked', asked.count), tail: [] };
  }

  const part = (
    key: 'waiting' | 'already' | 'modelOnly' | 'noEffort' | 'failed',
    count: number,
  ): TailPart[] => {
    if (count === 0) return [];
    const text = t(`subSession.switch.tail.${key}`, { count });
    return [{ join: t('subSession.switch.tail.join'), text, isBad: key === 'failed' }];
  };
  const there = isModelOnly ? many('modelOnly') : many('switched', 'already');
  const isChanged = isModelOnly
    ? rows.some((row) => row.model?.came === 'switched')
    : many('switched') > 0;
  const waiting = many('waiting');
  const rest = [
    ...(isModelOnly ? part('noEffort', there) : part('modelOnly', many('modelOnly'))),
    ...part('failed', many('failed', 'closed')),
  ];
  if (isChanged) {
    const title = there === rows.length ? say('done', there) : say('some', rows.length, there);
    return { title, tail: [...part('waiting', waiting), ...rest] };
  }
  if (waiting > 0) {
    return { title: say('later', waiting), tail: [...part('already', there), ...rest] };
  }
  if (there > 0) return { title: say('same', there), tail: rest };
  return { title: say('none', rows.length), tail: [] };
}

/** The whole of it, where a line is one piece of text. */
export function switchSentence(item: ToolChild, isLive: boolean, t: TFunction): string {
  const { title, tail } = switchTitle(item, isLive, t);
  return [title, ...tail.map(({ join, text }) => `${join}${text}`)].join('');
}

/** What came of one sub-session. */
export function outcomeWords(row: SwitchedSession, t: TFunction): string {
  const came = cameOf(row);
  const isSameModel = came === 'modelOnly' && row.model?.came === 'already';
  return t(`subSession.switch.row.${isSameModel ? 'effortLeft' : came}`);
}

/** Why it did not get all it was to; '' where nothing went wrong, or nobody said. */
export function reasonWords({ model, effort }: SwitchedSession, t: TFunction): string {
  const { reason, said } = [model, effort].find((part) => part?.reason) ?? {};
  if (!reason) return '';
  if (said) return t('subSession.switch.reason.refusedSaid', { said });
  return t(`subSession.switch.reason.${reason}`);
}

export interface SwitchNote {
  text: string;
  /** It says why nothing was switched. */
  isBad: boolean;
}

/** Why the whole call was refused, in the person's language; else as it was said. */
function refusalWords(output: string, t: TFunction): string {
  const refusal = switchRefusal(output);
  if (!refusal) return output.trim();
  return t(`subSession.switch.refused.${refusal.kind}`, { name: refusal.name });
}

/** The reason every one of `rows` shares; '' where they differ. */
function sharedReason(rows: readonly SwitchedSession[], t: TFunction): string {
  const reasons = new Set(rows.map((row) => reasonWords(row, t) || outcomeWords(row, t)));
  const [reason = ''] = reasons;
  return reasons.size === 1 ? reason : '';
}

/**
 * What the line's words leave out, in a sentence: why nothing was switched, or that nobody can
 * tell yet what was. Null where they say it all, and for an answer that reads as no list.
 */
export function switchNote(item: ToolChild, t: TFunction): SwitchNote | null {
  if (item.state === 'running') return null;
  if (isSwitchCutShort(item)) return { text: t('subSession.switch.stopped'), isBad: false };
  if (isSwitchUnanswered(item)) return { text: t('subSession.switch.unknown'), isBad: false };
  let text = '';
  if (item.state === 'error') text = refusalWords(item.output, t);
  else if (hasSwitchedNone(item)) text = sharedReason(switchedSessions(item) ?? [], t);
  return text ? { text, isBad: true } : null;
}
