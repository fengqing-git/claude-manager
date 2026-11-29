import { CircleAlert } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { networkCutBy } from '@/features/accounts/accountStatus';
import { describeAccountError } from '@/features/accounts/hiddenProxy';
import { useErrorActions } from '@/features/errors/useErrorActions';
import { currentLanguage } from '@/i18n';
import type { InstanceView } from '@/ipc/types';
import { Button } from '@/ui/Button';
import styles from './WorkspaceNotice.module.css';

/** Says why a running account is offline, and how to give it its proxy back. */
export function NetworkCutBanner({ view }: { view: InstanceView }) {
  const { t } = useTranslation();
  const error = networkCutBy(view.status);
  const actions = useErrorActions(error, { instanceId: view.instance.id });
  if (!error) return null;
  const language = currentLanguage();
  const text = describeAccountError(error, view, language);
  const stop = language === 'en' ? '. ' : '。';
  return (
    <div className={styles.notice} data-tone="danger" role="status">
      <span className={styles.icon} aria-hidden="true">
        <CircleAlert />
      </span>
      <p className={styles.message}>
        <strong>
          {t('status.networkCut', { name: view.instance.name })}
          {stop}
        </strong>
        {`${text.title}${stop}${text.hint}`}
      </p>
      {actions.length > 0 && (
        <div className={styles.actions}>
          {actions.map((action, index) => (
            <Button
              key={action.id}
              size="small"
              variant={index === 0 ? 'primary' : 'secondary'}
              onPress={action.onPress}
            >
              {action.label}
            </Button>
          ))}
        </div>
      )}
    </div>
  );
}
