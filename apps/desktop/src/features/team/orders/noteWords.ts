import type { TFunction } from 'i18next';
import type { TeamJob } from '@/ipc/types';

/**
 * A row's few words for a task's note, from its kind in the interface's language, without the
 * worker's name the row already shows; the daemon's own sentence shows only in the details.
 * Null for a note without a kind.
 */
export function noteWords(t: TFunction, job: Pick<TeamJob, 'noteKind'>) {
  return job.noteKind ? t(`teamOrders.note.${job.noteKind}`) : null;
}
