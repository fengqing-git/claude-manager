import { useNavigate } from '@tanstack/react-router';
import { UsersRound } from 'lucide-react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { InstanceId } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import { Tooltip } from '@/ui/Tooltip';
import styles from './TeamRolesBadge.module.css';
import { memberHref } from './teamRoles';
import { useAccountRoles } from './useAccountRoles';

/**
 * 「在 2 個團隊擔任：程式設計、測試」 beside an account's state: the only trace of collaboration on
 * the account's own pages. Pressing it shows the account among its first team's members.
 */
export function TeamRolesBadge({
  account,
  className,
}: {
  account: InstanceId;
  className?: string;
}) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const { teams, text } = useAccountRoles(account);
  const [first] = teams;
  if (!first || !text) return null;
  return (
    <Tooltip content={text}>
      <Button
        className={classNames(styles.badge, className)}
        aria-label={`${text}${t('common.listSeparator')}${t('teamsSettings.accountBadge.open')}`}
        onPress={() => void navigate({ href: memberHref(first.id, account) })}
      >
        <UsersRound aria-hidden="true" className={styles.icon} />
        <span className={styles.text}>{text}</span>
      </Button>
    </Tooltip>
  );
}

/** The quiet mark a sidebar row has room for; the row's name says the rest. */
export function TeamRolesMark({ title }: { title: string }) {
  return (
    <span className={styles.mark} title={title}>
      <UsersRound aria-hidden="true" />
    </span>
  );
}
