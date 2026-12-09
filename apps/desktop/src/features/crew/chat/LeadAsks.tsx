import { MessageCircleQuestionMark } from 'lucide-react';
import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import type { CrewAsk, CrewGoal } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { useFormat, useNow } from '@/lib/useFormat';
import { urgencyRank } from '../model/inbox';
import { AskBody } from '../rail/inbox/AskBody';
import styles from './LeadAsks.module.css';

function LeadAsk({ project, ask }: { project: string; ask: CrewAsk }) {
  const { t } = useTranslation();
  const format = useFormat();
  const now = useNow(60_000);
  const headId = useId();
  return (
    <section className={styles.card} aria-labelledby={headId}>
      <header className={styles.head}>
        <MessageCircleQuestionMark className={styles.mark} aria-hidden="true" />
        <h3 id={headId} className={styles.title}>
          {t('crewRail.leadAsks.title')}
        </h3>
        <span className={styles.when}>{format.relative(ask.at, now)}</span>
      </header>
      <AskBody project={project} goal={ask.goal} ask={ask} />
    </section>
  );
}

/**
 * 駕駛員's open questions to the person (`ask_user`), over its box, the most urgent first: answered
 * in one press or in their own words, and shown in the tray too.
 */
export function LeadAsks({ project, goal }: { project: string; goal: CrewGoal }) {
  const { t } = useTranslation();
  const asks = (goal.asks ?? [])
    .filter((ask) => ask.kind === 'question')
    .toSorted(
      (a, b) => urgencyRank(a.urgency) - urgencyRank(b.urgency) || a.at.localeCompare(b.at),
    );
  return (
    <Collapse isOpen={asks.length > 0}>
      {asks.length > 0 && (
        <section className={styles.asks} aria-label={t('crewRail.leadAsks.label')}>
          {asks.map((ask) => (
            <LeadAsk key={ask.id} project={project} ask={ask} />
          ))}
        </section>
      )}
    </Collapse>
  );
}
