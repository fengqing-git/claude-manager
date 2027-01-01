// How a member, an account or agent stands, in the same words wherever it is said: on a card, in
// the task list, the goals column and the `@` list. `Named` forms say whose state it is.
import type { TFunction } from 'i18next';
import { providerName } from '@/features/claudeChat/provider';
import type {
  CrewMember,
  CrewProblem,
  CrewShortage,
  PluginActor,
  TeamMemberName,
  TeamMemberRef,
} from '@/ipc/types';
import { isWindows } from '@/lib/platform';
import { spacedName, tightenPunctuation } from '@/lib/quotes';
import { pluginName } from './plugins';
import {
  doubtedKey,
  refusedKey,
  type ShownWorker,
  type SignInReading,
  type SignInTrouble,
  saidInstead,
} from './signIns';
import { plainName, providerOfWorker, untoldProvider } from './workers';

/** How a line reads at a glance: at work, the person's move, resting, in trouble, done, just there. */
export type LineTone = 'live' | 'you' | 'rest' | 'danger' | 'ok' | 'quiet';

export interface StateWords {
  text: string;
  tone: LineTone;
}

/** A moment as a clock reads it, on the language's own terms. */
export type Clock = (at: string) => string;

/** Where an agent runs: this Mac, or this computer on Windows. */
export function placeWord(t: TFunction): string {
  return t(isWindows() ? 'crewLineup.place.windows.mac' : 'crewLineup.place.mac');
}

/**
 * A worker for a sentence about what keeps it from working, such as a sign-in that ended: an
 * account can have one agent of each provider, so it is said which, whether or not its name tells.
 * 「Personal 的 Codex」
 */
export function fullName(t: TFunction, whose: TeamMemberName): string {
  const provider = providerOfWorker(whose.worker);
  if (!provider) return whose.name;
  const name = spacedName(plainName(whose));
  return tightenPunctuation(t('crew.state.whose', { name, provider: providerName(provider) }));
}

/**
 * Why a worker cannot work; `gone` is one no longer here, no problem one that is not known.
 * `trouble` is what `signed_out` comes to where it is not only that an account has to sign in again.
 */
export function problemWords(
  t: TFunction,
  problem: CrewProblem | 'gone' | undefined,
  name?: string,
  trouble?: SignInTrouble,
): string {
  if (problem === 'gone') return t('crew.state.problem.gone', { place: placeWord(t) });
  if (problem === 'org_settings') {
    return name === undefined
      ? t('crewRail.problem.orgSettings')
      : tightenPunctuation(t('crewRail.problem.orgSettingsNamed', { name: spacedName(name) }));
  }
  const instead = problem === 'signed_out' ? saidInstead(trouble) : undefined;
  const told = instead ?? problem ?? 'plain';
  return name === undefined
    ? t(`crew.state.problem.${told}`)
    : tightenPunctuation(t(`crew.state.problemNamed.${told}`, { name: spacedName(name) }));
}

/**
 * What helps where that is not only signing in: what 協作 cannot use, where a refused key is, or
 * that a key set since is read once the account starts.
 */
export function signInHint(
  t: TFunction,
  { trouble, isReadAtStart }: SignInReading,
): string | undefined {
  if (isReadAtStart) return t('crew.state.startFirst');
  const key = refusedKey(trouble);
  if (key) return t(`crew.state.mend.${key}`);
  const doubted = doubtedKey(trouble);
  if (doubted) return t(`engine.known.still.${doubted}`);
  switch (trouble) {
    case 'desktop_api':
      return t('engine.known.api');
    case 'terminal_api':
    case 'terminal_token':
      return t('engine.known.terminal');
    case 'declined_key':
      return t('engine.known.declinedKey');
    default:
      return undefined;
  }
}

/**
 * The lines under a `signed_out`: what helps, and what the program `said`. That says nothing more
 * where 協作 cannot use what is there; of a key, it may say why it was refused.
 */
export function signInLines(
  t: TFunction,
  reading: SignInReading,
  said: string | undefined,
): string[] {
  const { trouble } = reading;
  const hint = signInHint(t, reading);
  const saysMore = trouble === undefined || refusedKey(trouble) || doubtedKey(trouble);
  const shown = hint === undefined || saysMore ? said : undefined;
  return [hint, shown].filter((line): line is string => Boolean(line));
}

/** What only waits for the person is not trouble. */
export function problemTone(problem: CrewProblem | 'gone' | undefined): LineTone {
  return problem === 'needs_authorization' ? 'you' : 'danger';
}

/** At its usage limit, and until when if that is known. */
export function restWords(
  t: TFunction,
  until: string | undefined,
  clock: Clock,
  name?: string,
): string {
  const time = until === undefined ? null : clock(until);
  if (name === undefined) {
    return time === null ? t('crew.state.resting') : t('crew.state.restingUntil', { time });
  }
  return tightenPunctuation(
    time === null
      ? t('crew.state.restingNamed', { name: spacedName(name) })
      : t('crew.state.restingUntilNamed', { name: spacedName(name), time }),
  );
}

/** Held by the person, or by the plugin `by` names. */
export function heldWords(t: TFunction, name?: string, by?: PluginActor): string {
  const plugin = by ? pluginName(t, by) : undefined;
  if (name === undefined) {
    return plugin === undefined ? t('crew.state.held') : t('crew.state.heldByPlugin', { plugin });
  }
  return tightenPunctuation(
    plugin === undefined
      ? t('crew.state.heldNamed', { name: spacedName(name) })
      : t('crew.state.heldNamedByPlugin', { name: spacedName(name), plugin }),
  );
}

/** What there is too little of to start on `name`, and what helps. */
export function shortWords(t: TFunction, short: CrewShortage | undefined, name?: string): string {
  if (name === undefined && (short === 'linux' || short === 'connections')) {
    return t(`crew.short.beside.${short}`);
  }
  return tightenPunctuation(t(`crew.short.${short ?? 'plain'}`, { name: spacedName(name ?? '') }));
}

/** A time that has passed says nothing any more; the next `crew.workers` brings the state. */
export function stillAhead(until: string | undefined, now: number): string | undefined {
  return until !== undefined && Date.parse(until) > now ? until : undefined;
}

/** Why a worker takes nothing now; null while it may. */
function blockWords(
  t: TFunction,
  worker: ShownWorker | null | undefined,
  now: number,
  clock: Clock,
): StateWords | null {
  if (worker === null) return { text: problemWords(t, 'gone'), tone: 'danger' };
  if (worker?.state === 'unavailable') {
    return {
      text: problemWords(t, worker.problem, undefined, worker.trouble),
      tone: problemTone(worker.problem),
    };
  }
  if (worker?.state === 'resting') {
    return { text: restWords(t, stillAhead(worker.until, now), clock), tone: 'rest' };
  }
  return null;
}

/** After a worker's name in a list of `them`: whose agent it is, where only its face shows that. */
export function untoldWords(
  t: TFunction,
  worker: TeamMemberRef,
  them: readonly { worker: TeamMemberRef }[],
): string {
  const provider = untoldProvider(worker, them);
  return provider ? `${t('common.listSeparator')}${providerName(provider)}` : '';
}

/** How a worker stands whatever its cards, for a list to pick from. */
export function workerWords(
  t: TFunction,
  worker: ShownWorker | null,
  now: number,
  clock: Clock,
): StateWords {
  const blocked = blockWords(t, worker, now, clock);
  if (blocked || worker === null) return blocked ?? { text: '', tone: 'quiet' };
  const count = worker.running.length + (worker.leading?.length ?? 0);
  return {
    text: count > 0 ? t('crew.state.busy', { count }) : t('crew.state.ready'),
    tone: 'quiet',
  };
}

/** How a card stands and how much of its room is taken, for a list of members. */
export function memberWords(
  t: TFunction,
  member: CrewMember,
  worker: ShownWorker | null | undefined,
  running: number,
  now: number,
  clock: Clock,
): StateWords {
  if (member.isHeld) return { text: heldWords(t, undefined, member.heldBy), tone: 'quiet' };
  const blocked = blockWords(t, worker, now, clock);
  if (blocked) return blocked;
  return running > 0
    ? { text: t('crew.state.busyOf', { running, seats: member.seats }), tone: 'live' }
    : { text: t('crew.state.ready'), tone: 'quiet' };
}
