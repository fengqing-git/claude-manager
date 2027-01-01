import { useTranslation } from 'react-i18next';
import { useInstances } from '@/ipc/queries';
import type { TeamMemberRef } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import { accountOf, providerOfWorker } from '../model/workers';
import styles from './AntigravityNote.module.css';

export const isAntigravity = (worker: TeamMemberRef) => providerOfWorker(worker) === 'antigravity';

/**
 * What the person ought to know before an account's Antigravity goes on a card, or its project is
 * given a folder. Among those `offered`: what it starts by itself in the project's folders. The
 * press that follows is their word that it may, and the daemon takes it for that
 * (`crew/consent.rs`), so this shows wherever there is such a press. And where one `chosen` goes
 * by a Google account, that a key is the better way to have it work with nobody watching.
 */
export function AntigravityNote({
  id,
  offered = [],
  chosen = [],
  className,
}: {
  /** What it stands by names it, for those who hear the page. */
  id?: string;
  offered?: readonly TeamMemberRef[];
  chosen?: readonly TeamMemberRef[];
  className?: string;
}) {
  const { t } = useTranslation();
  const { data: instances } = useInstances();
  const isByGoogle = (worker: TeamMemberRef) => {
    const account = accountOf(worker);
    const view = instances?.find((each) => each.instance.id === account);
    const status = view?.status.providers?.find((each) => each.provider === 'antigravity');
    return status?.signIn.kind === 'account';
  };
  const lines = [
    ...(offered.some(isAntigravity) ? [t('crewLineup.antigravity.startsThere')] : []),
    ...(chosen.filter(isAntigravity).some(isByGoogle) ? [t('agy.crew.unattended')] : []),
  ];
  if (lines.length === 0) return null;
  return (
    <div id={id} className={classNames(styles.note, className)} data-antigravity-note="">
      {lines.map((line) => (
        <p key={line}>{line}</p>
      ))}
    </div>
  );
}
