import { useNavigate } from '@tanstack/react-router';
import { UsersRound } from 'lucide-react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { InstanceId } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import { Tooltip } from '@/ui/Tooltip';
import styles from './CrewSeatsBadge.module.css';
import { useCrewSeats } from './useCrewSeats';

/**
 * 「在 2 個專案擔任：前端、駕駛員」 beside an account's state: the only trace of 協作 on the account's
 * own pages. Pressing it shows the lineup of its first project.
 */
export function CrewSeatsBadge({
  account,
  className,
}: {
  account: InstanceId;
  className?: string;
}) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const { projects, text } = useCrewSeats(account);
  const [first] = projects;
  if (!first || !text) return null;
  return (
    <Tooltip content={text}>
      <Button
        className={classNames(styles.badge, className)}
        aria-label={`${text}${t('common.listSeparator')}${t('crew.seats.open')}`}
        onPress={() => void navigate({ to: '/team', search: { project: first.id, tab: 'lineup' } })}
      >
        <UsersRound aria-hidden="true" className={styles.icon} />
        <span className={styles.text}>{text}</span>
      </Button>
    </Tooltip>
  );
}

/** The quiet mark a sidebar row has room for; the row's name says the rest. */
export function CrewSeatsMark({ title }: { title: string }) {
  return (
    <span className={styles.mark} title={title}>
      <UsersRound aria-hidden="true" />
    </span>
  );
}
