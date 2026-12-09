// What is said of a command before the person reads it whole: the member's own summary, and
// 駕駛員's advice where it passed the command on.
import { Hourglass, ThumbsDown, ThumbsUp } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { CrewPassedOn } from '@/ipc/types';
import { tightenPunctuation } from '@/lib/quotes';
import { LEAD_DECIDES_MINUTES } from '../model/approval';
import styles from './Approval.module.css';

/** The member's words on what the command reads, writes and risks: a claim, set apart as one. */
export function CommandSummary({
  name,
  text,
  isCompact = false,
}: {
  /** The member's name; empty where it is not known. */
  name: string;
  text: string;
  isCompact?: boolean;
}) {
  const { t } = useTranslation();
  return (
    <div className={styles.summary} data-compact={isCompact || undefined}>
      <p className={styles.summaryBy}>
        {name
          ? tightenPunctuation(t('crewTask.approval.summaryBy', { name }))
          : t('crewTask.approval.summaryBare')}
      </p>
      <p className={styles.summaryText}>{text}</p>
    </div>
  );
}

/** 駕駛員's advice on a command it passed on, or that it did not decide in time. */
export function LeadAdvice({ passedOn }: { passedOn: CrewPassedOn }) {
  const { t } = useTranslation();
  const { advice } = passedOn;
  if (!advice) {
    return (
      <p className={styles.late}>
        <Hourglass aria-hidden="true" />
        {t('crewTask.approval.notDecided', { minutes: LEAD_DECIDES_MINUTES })}
      </p>
    );
  }
  const Lean = advice.approve ? ThumbsUp : ThumbsDown;
  const note = advice.note?.trim();
  return (
    <div className={styles.advice} data-leans={advice.approve ? 'approve' : 'deny'}>
      <p className={styles.adviceHead}>
        <Lean aria-hidden="true" />
        {t(advice.approve ? 'crewTask.approval.adviseApprove' : 'crewTask.approval.adviseDeny')}
      </p>
      {note && <p className={styles.adviceNote}>{note}</p>}
    </div>
  );
}
