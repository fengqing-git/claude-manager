// The words a member card and its popover say: its state line, its model and effort, and the
// sentence a screen reader hears for the whole card.
import type { TFunction } from 'i18next';
import { effortLabel } from '@/features/team/effortLabel';
import type { AgentOptions, TeamJob, TeamWorkerRest, TeamWorkerView } from '@/ipc/types';
import { isWindows } from '@/lib/platform';
import { shortTime } from '../settings/members/memberModel';
import {
  canEndRest,
  choiceLabel,
  isHold,
  type Rest,
  type SeatChoices,
  type SeatState,
} from './lineupModel';

export type LineTone = 'plain' | 'rest' | 'danger';

export interface SeatLine {
  /** What the card has room for: short enough that a time or a count is never cut off. */
  text: string;
  /** The whole sentence, for the card's name and its hover, when the card says less. */
  full?: string;
  /** Said after the text and never shortened, as 「+1」 for a second task. */
  extra?: string;
  tone: LineTone;
}

/** Why the scheduler gives it nothing new, and until when, in the words the old page used. */
export function restText(t: TFunction, rest: TeamWorkerRest, time: string): string {
  switch (rest.reason) {
    case 'sign_in_ended':
      return t('team.who.restSignInEnded');
    case 'memory_low':
      return t('team.who.restMemoryLow');
    case 'connections_full':
      return t('team.who.restConnectionsFull');
    case 'held':
      return t('teamsSettings.rest.held');
    case 'start_failures':
      return t('team.who.restStartFailures', { time });
    default:
      return rest.window
        ? t(`team.quota.state.limited.${rest.window}`, { time })
        : t('team.who.restQuota', { time });
  }
}

/**
 * The card's few words for a rest: until when, or what holds it. Why sits in the card's name,
 * its hover and its popover.
 */
function restShort(t: TFunction, rest: TeamWorkerRest, time: string): string {
  switch (rest.reason) {
    case 'sign_in_ended':
      return t('teamsSettings.seat.signedOut');
    case 'memory_low':
      return t('teamsSettings.seat.memoryLow');
    case 'connections_full':
      return t('teamsSettings.seat.connectionsFull');
    case 'held':
      return t('teamsSettings.seat.paused');
    default:
      return time ? t('teamsSettings.seat.back', { time }) : t('teamsSettings.seat.resting');
  }
}

/** What the rest means for its tasks. Past an account's usage limit even a named task waits. */
export function restHint(t: TFunction, rest: TeamWorkerRest): string {
  if (rest.reason === 'memory_low') return t('team.who.memoryHint');
  if (rest.reason === 'held') return t('teamsSettings.rest.heldHint');
  if (isHold(rest)) return t('team.who.holdHint');
  if (rest.helper !== undefined && rest.reason === 'quota') {
    return t('team.who.restHintAccountQuota');
  }
  return t('team.who.restHint');
}

/** Where an agent runs: this Mac, or this computer on Windows. */
export function placeWord(t: TFunction): string {
  return t(isWindows() ? 'teamsSettings.seat.windows.place' : 'teamsSettings.seat.place');
}

/**
 * The card's second line: what a 監工 member hosts, the task a member does, or how it stands
 * when it does nothing here.
 */
export function seatLine({
  t,
  state,
  view,
  isLead,
  isAgent,
  hosting,
  jobs,
  now,
  locale,
  rest,
}: {
  t: TFunction;
  state: SeatState;
  view: TeamWorkerView | undefined;
  isLead: boolean;
  isAgent: boolean;
  hosting: number;
  jobs: readonly TeamJob[];
  now: number;
  locale: string;
  /** The scheduler's rest for it, which says why more exactly than the member view. */
  rest?: Rest;
}): SeatLine {
  if (rest) {
    const until = rest.until ? shortTime(rest.until, now, locale) : '';
    return {
      text: restShort(t, rest, until),
      full: restText(t, rest, until),
      tone: canEndRest(rest) ? 'rest' : rest.reason === 'held' ? 'plain' : 'danger',
    };
  }
  const time = view?.until ? shortTime(view.until, now, locale) : null;
  let line: SeatLine;
  if (state === 'paused') line = { text: t('teamsSettings.seat.paused'), tone: 'plain' };
  else if (state === 'resting') {
    switch (view?.state) {
      case 'five_hour_limit':
        line = time
          ? {
              text: t('teamsSettings.seat.back', { time }),
              full: t('teamsSettings.seat.fiveHour', { time }),
              tone: 'rest',
            }
          : { text: t('teamsSettings.seat.fiveHourUntimed'), tone: 'rest' };
        break;
      case 'weekly_limit':
        line = time
          ? {
              text: t('teamsSettings.seat.back', { time }),
              full: t('teamsSettings.seat.weekly', { time }),
              tone: 'rest',
            }
          : { text: t('teamsSettings.seat.weeklyUntimed'), tone: 'rest' };
        break;
      default:
        line = {
          text: time ? t('teamsSettings.seat.back', { time }) : t('teamsSettings.seat.resting'),
          full: time ? t('teamsSettings.seat.restingUntil', { time }) : undefined,
          tone: 'rest',
        };
    }
  } else if (state === 'problem') {
    line = {
      text: t(
        view?.state === 'signed_out'
          ? 'teamsSettings.seat.signedOut'
          : 'teamsSettings.seat.unavailable',
      ),
      tone: 'danger',
    };
  } else if (isLead && hosting > 0) {
    line = { text: t('teamsSettings.seat.hosting', { count: hosting }), tone: 'plain' };
  } else if (jobs.length > 0) {
    const title = jobs[0]?.title ?? '';
    line =
      jobs.length > 1
        ? {
            text: title,
            full: t('teamsSettings.seat.tasks', { title, count: jobs.length }),
            extra: t('teamsSettings.seat.moreTasks', { count: jobs.length - 1 }),
            tone: 'plain',
          }
        : { text: title, tone: 'plain' };
  } else if (view?.state === 'nearly_full') {
    line = { text: t('teamsSettings.seat.nearlyFull'), tone: 'rest' };
  } else if (state === 'working') {
    line = { text: t('teamsSettings.seat.busy'), tone: 'plain' };
  } else if (view?.state === 'working') {
    // 「在其他地方工作」 leaves no room for where an agent runs; the card's name keeps both.
    line = isAgent
      ? {
          text: t('teamsSettings.seat.elsewhereShort'),
          full: t('teamsSettings.seat.agentLine', {
            place: placeWord(t),
            state: t('teamsSettings.seat.elsewhere'),
          }),
          tone: 'plain',
        }
      : { text: t('teamsSettings.seat.elsewhere'), tone: 'plain' };
    return line;
  } else {
    line = { text: t('teamsSettings.seat.idle'), tone: 'plain' };
  }
  if (isAgent && line.tone === 'plain' && jobs.length === 0) {
    return {
      ...line,
      text: t('teamsSettings.seat.agentLine', { place: placeWord(t), state: line.text }),
    };
  }
  return line;
}

export interface ChoiceWords {
  model: string;
  modelIsOwn: boolean;
  effort: string | null;
  effortIsOwn: boolean;
}

/** The model and effort as the card shows them; a member without either says whose default. */
export function choiceWords(
  t: TFunction,
  choices: SeatChoices,
  isAgent: boolean,
  options?: AgentOptions,
): ChoiceWords {
  return {
    model: choices.model
      ? choiceLabel(choices.model.value, options)
      : t(isAgent ? 'teamsSettings.seat.agentDefault' : 'teamsSettings.seat.accountDefault'),
    modelIsOwn: choices.model?.isOwn ?? false,
    effort: choices.effort ? effortLabel(choices.effort.value, t) : null,
    effortIsOwn: choices.effort?.isOwn ?? false,
  };
}

/** 「Opus 5.5 · 極高」, with 「跟角色」 before what the member only follows. */
export function choicesSentence(t: TFunction, words: ChoiceWords): string {
  const model = words.modelIsOwn
    ? words.model
    : t('teamsSettings.seat.follows', { value: words.model });
  if (!words.effort) return model;
  const effort = words.effortIsOwn
    ? words.effort
    : t('teamsSettings.seat.follows', { value: words.effort });
  return `${model} · ${effort}`;
}
