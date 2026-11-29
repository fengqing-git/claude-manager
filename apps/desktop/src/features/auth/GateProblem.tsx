import { CloudOff } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { toApiError } from '@/ipc/errors';
import { Button } from '@/ui/Button';
import { classNames } from '@/ui/classNames';
import { Disclosure } from '@/ui/Disclosure';
import styles from './GateProblem.module.css';
import { GateWindow } from './GateWindow';
import { ServiceRecovery } from './ServiceRecovery';
import type { AuthGateState } from './useAuthGate';
import { useServiceRecovery } from './useServiceRecovery';

/**
 * The sign-in status never arrived. Retrying comes first; when the background service stopped
 * answering, the window offers what the shell can do without it.
 */
export function GateProblem({ gate }: { gate: AuthGateState }) {
  const { t } = useTranslation();
  const error = toApiError(gate.error);
  const text = describeError(error, currentLanguage());
  const recovery = useServiceRecovery(() => void gate.retry());
  return (
    <GateWindow>
      <div className={styles.problem}>
        <CloudOff className={styles.icon} aria-hidden="true" />
        <h1 className={styles.title} tabIndex={-1} data-page-title>
          {t('authGate.loadFailed')}
        </h1>
        <p className={styles.hint}>{text.hint || text.title}</p>
        <Button
          variant="primary"
          isPending={gate.isRetrying}
          isDisabled={recovery.isRestarting}
          onPress={() => void gate.retry()}
        >
          {t('common.retry')}
        </Button>
        <Disclosure title={t('common.details')} level={2} className={styles.details}>
          <dl className={classNames(styles.detailList, 'selectable')}>
            <dt>{t('common.errorCode')}</dt>
            <dd className="mono">{error.code}</dd>
            <dt>{t('common.errorMessage')}</dt>
            <dd className="mono">{error.message}</dd>
          </dl>
        </Disclosure>
        <ServiceRecovery recovery={recovery} />
      </div>
    </GateWindow>
  );
}
