// Workers' records (成績) as the daemon keeps and reads them (docs/team-dispatch.md〈成績〉), in
// the same whole numbers: thousandths of a task or round, decayed by whole days at 2^(−1/30) a
// day by a table of millionths, and the capability the scheduler scores with once a record has
// three outcomes (`teams::outcomes::Record`, `cm_store::decay`).
import type { ProfileClass, TeamMemberRef, TeamOutcomeStat, WorkKind } from '../../types';

/** One task (or round) in a record's counts. */
export const OUTCOME_UNIT = 1000;
/** `MIN_OUTCOME_SAMPLE`, `OUTCOME_PRIOR_WEIGHT`, `CAPABLE_BY_RECORD`. */
const MIN_SAMPLE = 3;
const PRIOR_WEIGHT = 5;
const CAPABLE_BY_RECORD = 600;
const STRONG = 1000;
const NOT_STRONG = 450;
const DAY_MS = 24 * 60 * 60 * 1000;
const HALF_LIFE_DAYS = 30;
/** 2^(−d/30) in millionths for d in 0..30, rounded, as the store's table. */
const DECAY = [
  1_000_000, 977_160, 954_842, 933_033, 911_722, 890_899, 870_551, 850_667, 831_238, 812_252,
  793_701, 775_572, 757_858, 740_549, 723_635, 707_107, 690_956, 675_175, 659_754, 644_685, 629_961,
  615_572, 601_513, 587_774, 574_349, 561_231, 548_412, 535_887, 523_647, 511_687,
];

/** One worker's record for one class and kind, as stored: decayed up to `decayedAt`. */
export interface OutcomeRecord {
  worker: TeamMemberRef;
  class: ProfileClass;
  kind: WorkKind;
  /** Thousandths. */
  tasks: number;
  accepted: number;
  firstPass: number;
  rounds: number;
  /** Run time of the accepted tasks. */
  seconds: number;
  /** Outcomes recorded, never decayed. */
  count: number;
  decayedAt: number;
  updatedAt: number;
}

/** `value` after `days` whole days. */
export function decay(value: number, days: number): number {
  if (days <= 0 || value <= 0) return Math.max(0, value);
  const halvings = Math.floor(days / HALF_LIFE_DAYS);
  if (halvings >= 63) return 0;
  const factor = DECAY[days % HALF_LIFE_DAYS] ?? DECAY[0] ?? 1_000_000;
  const scaled = Math.floor((value * factor + 500_000) / 1_000_000);
  return Math.floor(scaled / 2 ** halvings);
}

/** The record as it weighs at `now`; what is left of a day carries over. */
export function decayedTo(record: OutcomeRecord, now: number): OutcomeRecord {
  const days = Math.floor(Math.max(0, now - record.decayedAt) / DAY_MS);
  if (days === 0) return { ...record };
  return {
    ...record,
    tasks: decay(record.tasks, days),
    accepted: decay(record.accepted, days),
    firstPass: decay(record.firstPass, days),
    rounds: decay(record.rounds, days),
    seconds: decay(record.seconds, days),
    decayedAt: record.decayedAt + days * DAY_MS,
  };
}

const perMille = (part: number, whole: number) =>
  whole <= 0 ? 0 : Math.min(1000, Math.floor((Math.max(0, part) * 1000) / whole));

/** What the scheduler reads of a record at `now` (`Record::of`). */
export function readRecord(stored: OutcomeRecord, now: number) {
  const decayed = decayedTo(stored, now);
  const tasks = Math.max(0, decayed.tasks);
  const firstPass = perMille(decayed.firstPass, tasks);
  const roundsPart = decayed.rounds <= 0 ? 1000 : perMille(tasks, decayed.rounds);
  const roundsTenths =
    tasks === 0
      ? 0
      : Math.floor((Math.max(0, decayed.rounds) * 10 + Math.floor(tasks / 2)) / tasks);
  const averageMinutes =
    decayed.accepted > 0
      ? Math.floor(
          (Math.floor((Math.max(0, decayed.seconds) * OUTCOME_UNIT) / decayed.accepted) + 30) / 60,
        )
      : undefined;
  const score = Math.floor((7 * firstPass + 3 * roundsPart) / 10);
  const capability = (prior: number) => {
    if (decayed.count < MIN_SAMPLE) return undefined;
    const weight = PRIOR_WEIGHT * OUTCOME_UNIT;
    return Math.floor((prior * weight + score * tasks) / (weight + tasks));
  };
  return { count: decayed.count, firstPass, roundsTenths, averageMinutes, capability };
}

/** One record as `teams.outcomes` answers it; `strengths` are the worker's for this class. */
export function statOf(
  record: OutcomeRecord,
  strengths: readonly WorkKind[],
  now: number,
): TeamOutcomeStat {
  const read = readRecord(record, now);
  const isStrong = strengths.includes(record.kind);
  const capability = read.capability(isStrong ? STRONG : NOT_STRONG);
  const isCapable = isStrong || (read.capability(NOT_STRONG) ?? 0) >= CAPABLE_BY_RECORD;
  return {
    worker: structuredClone(record.worker),
    class: record.class,
    kind: record.kind,
    tasks: read.count,
    firstPassPercent: Math.floor(read.firstPass / 10),
    roundsTenths: read.roundsTenths,
    ...(read.averageMinutes === undefined ? {} : { averageMinutes: read.averageMinutes }),
    ...(capability === undefined ? {} : { capability }),
    ...(isStrong ? { isStrong: true } : {}),
    ...(isCapable ? { isCapable: true } : {}),
    updatedAt: new Date(record.updatedAt).toISOString(),
  };
}

/** One finished turn of a task, for the member it counts for. */
export interface OutcomeDelta {
  isAccepted: boolean;
  isFirstPass: boolean;
  /** 1 plus the send-backs of its turn. */
  rounds: number;
  /** Its runs' time, for an accepted task. */
  seconds: number;
}

/** The record with one more outcome, decayed to `now` first. */
export function withOutcome(
  record: OutcomeRecord,
  delta: OutcomeDelta,
  now: number,
): OutcomeRecord {
  const decayed = decayedTo(record, now);
  return {
    ...decayed,
    tasks: decayed.tasks + OUTCOME_UNIT,
    accepted: decayed.accepted + (delta.isAccepted ? OUTCOME_UNIT : 0),
    firstPass: decayed.firstPass + (delta.isAccepted && delta.isFirstPass ? OUTCOME_UNIT : 0),
    rounds: decayed.rounds + Math.max(1, delta.rounds) * OUTCOME_UNIT,
    seconds: decayed.seconds + (delta.isAccepted ? Math.max(0, Math.round(delta.seconds)) : 0),
    count: decayed.count + 1,
    updatedAt: now,
  };
}
