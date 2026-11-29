// What phase 2 keeps on a task (docs/team-dispatch.md): its merge into the goal's integration
// branch, its cross review, its escalation, and — for Claude Manager's own tasks — what it
// resolves or reviews. As marks for a card, in the order they matter.
import type {
  TeamHistoryEntry,
  TeamJob,
  TeamMergeItem,
  TeamReviewVerdict,
  TeamSpeaker,
} from '@/ipc/types';

export type FlowMark =
  | { kind: 'integrates'; job: string; round: number }
  | { kind: 'reviews'; job: string; round: number }
  | { kind: 'merge'; item: TeamMergeItem }
  | { kind: 'review'; round: number; verdict: TeamReviewVerdict | null; isOpen: boolean }
  | { kind: 'escalation'; level: number };

/**
 * A task's marks: what it resolves or reviews, then where its merge stands — or, before it is
 * accepted, how its cross review went — then its escalation once past its first member. A
 * review that ended without a verdict (none given, its task failed or was cancelled) has no
 * mark: a card cannot say how it went.
 */
export function flowMarks(job: TeamJob): FlowMark[] {
  const place = job.place;
  if (!place) return [];
  const marks: FlowMark[] = [];
  if (place.integrates) {
    marks.push({ kind: 'integrates', job: place.integrates.job, round: place.integrates.round });
  }
  if (place.reviews) {
    marks.push({ kind: 'reviews', job: place.reviews.job, round: place.reviews.round });
  }
  if (place.merge) marks.push({ kind: 'merge', item: place.merge });
  else if (place.review && (place.review.job !== undefined || place.review.verdict)) {
    marks.push({
      kind: 'review',
      round: place.review.round,
      verdict: place.review.job ? null : (place.review.verdict ?? null),
      isOpen: place.review.job !== undefined,
    });
  }
  if (place.escalation && place.escalation.level >= 2) {
    marks.push({ kind: 'escalation', level: place.escalation.level });
  }
  return marks;
}

/** Who handed the task out, as its history's first entry says. */
export function createdBy(entries: readonly TeamHistoryEntry[] | undefined): TeamSpeaker | null {
  const created = entries?.find((entry) => entry.kind === 'created');
  return created?.kind === 'created' ? created.by : null;
}

export type CrossReviewEntry = Extract<TeamHistoryEntry, { kind: 'cross_review' }>;

/** The latest round of cross review that said something: a verdict with its findings. */
export function latestReview(
  entries: readonly TeamHistoryEntry[] | undefined,
): CrossReviewEntry | undefined {
  return (entries ?? [])
    .filter((entry): entry is CrossReviewEntry => entry.kind === 'cross_review')
    .at(-1);
}

/** Whether there is anything for the detail's 合併與審查 block to say. */
export function hasFlow(job: TeamJob, entries: readonly TeamHistoryEntry[] | undefined): boolean {
  const place = job.place;
  if (!place) return false;
  return (
    place.merge !== undefined ||
    place.review !== undefined ||
    place.reviews !== undefined ||
    place.integrates !== undefined ||
    (place.escalation !== undefined && place.escalation.level >= 2) ||
    latestReview(entries) !== undefined
  );
}
