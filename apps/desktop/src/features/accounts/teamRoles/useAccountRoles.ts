import { useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import { useTeams } from '@/ipc/teamsQueries';
import type { InstanceId } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { type AccountRoles, accountRoles } from './teamRoles';

export interface AccountRolesText extends AccountRoles {
  /** 「在 2 個團隊擔任：程式設計、測試」, or empty while it is in no team. */
  text: string;
}

export function useAccountRoles(account: InstanceId): AccountRolesText {
  const { t } = useTranslation();
  const format = useFormat();
  const { data: teams } = useTeams();
  return useMemo(() => {
    const found = accountRoles(teams, account, t);
    const text =
      found.teams.length > 0
        ? t('teamsSettings.accountBadge.text', {
            count: found.teams.length,
            roles: format.list(found.roles),
          })
        : '';
    return { ...found, text };
  }, [teams, account, t, format]);
}
