import { ArrowUpRight } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { taskName } from '@/features/team/orders/taskTitle';
import styles from './FlowBlock.module.css';

/** Another task, named by its title, as a link that opens it in this sheet's place. */
export function TaskLink({
  job,
  title,
  label,
  onOpen,
}: {
  job: string;
  title: string | undefined;
  /** The words, when not 「打開「…」」. */
  label?: string;
  onOpen: () => void;
}) {
  const { t } = useTranslation();
  const named = title === undefined ? t('teamsIntegration.someTask') : taskName(t, title);
  return (
    <button type="button" className={styles.link} data-job={job} title={title} onClick={onOpen}>
      <span className={styles.linkText}>
        {label ?? t('teamsIntegration.detail.open', { title: named })}
      </span>
      <ArrowUpRight aria-hidden="true" />
    </button>
  );
}
