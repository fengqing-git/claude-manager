import { Radio, RadioGroup } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import type { InstanceId, InstanceView } from '@/ipc/types';
import type { LeaderSummary } from '../mapModel';
import styles from './LeaderSwitcher.module.css';

/** Which main account's map shows, when more than one hands out tasks: face, name, what runs. */
export function LeaderSwitcher({
  summaries,
  instances,
  value,
  onChange,
}: {
  summaries: readonly LeaderSummary[];
  instances: readonly InstanceView[] | undefined;
  value: InstanceId;
  onChange: (leader: InstanceId) => void;
}) {
  const { t } = useTranslation();
  return (
    <RadioGroup
      aria-label={t('teamMap.switcher.label')}
      orientation="horizontal"
      value={value}
      onChange={onChange}
      className={styles.switcher}
    >
      {summaries.map((summary) => {
        const instance = instances?.find((view) => view.instance.id === summary.leader)?.instance;
        const name = instance?.name ?? t('teamMap.centre.unknown');
        const running = t('teamMap.summary.running', { count: summary.running });
        return (
          <Radio
            key={summary.leader}
            value={summary.leader}
            className={styles.choice}
            aria-label={`${name}, ${running}`}
          >
            {instance && <AccountAvatar instance={instance} size="tiny" />}
            <span className={styles.name}>{name}</span>
            {summary.running > 0 && (
              <span className={styles.count} aria-hidden="true">
                {summary.running}
              </span>
            )}
          </Radio>
        );
      })}
    </RadioGroup>
  );
}
