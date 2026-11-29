import { ProgressBar } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useDeliveries } from '@/ipc/queries';
import type { DeliveryUpdate } from '@/ipc/types';
import { Spinner } from '@/ui/Spinner';
import styles from './DeliveryProgress.module.css';
import { deliveryName } from './deliveryName';

/** A ring that fills as the copy arrives, the size of an account's avatar beside it. */
function Ring({ percentage }: { percentage: number }) {
  const circumference = 2 * Math.PI * 6.25;
  return (
    <svg className={styles.ring} viewBox="0 0 16 16" aria-hidden="true">
      <circle className={styles.track} cx="8" cy="8" r="6.25" />
      <circle
        className={styles.arc}
        cx="8"
        cy="8"
        r="6.25"
        strokeDasharray={circumference}
        strokeDashoffset={circumference * (1 - Math.min(Math.max(percentage, 0), 100) / 100)}
      />
    </svg>
  );
}

function DeliveryRow({ delivery }: { delivery: DeliveryUpdate }) {
  const { t } = useTranslation();
  const name = deliveryName(delivery.fileName);
  const isImporting = delivery.state === 'importing';
  const percent = isImporting ? undefined : delivery.percent;
  const label = name
    ? t(isImporting ? 'delivery.importing' : 'delivery.downloading', { name })
    : t(isImporting ? 'delivery.importingUnnamed' : 'delivery.downloadingUnnamed');
  return (
    <ProgressBar
      className={styles.row}
      aria-label={label}
      value={percent ?? 0}
      isIndeterminate={percent === undefined}
      valueLabel={isImporting ? t('delivery.importingShort') : undefined}
    >
      {({ percentage, valueText }) => (
        <>
          <span className={styles.icon}>
            {percent === undefined ? <Spinner /> : <Ring percentage={percentage ?? 0} />}
          </span>
          <span className={styles.label} title={label} aria-hidden="true">
            {name ?? t('delivery.unnamed')}
          </span>
          <span className={styles.value} aria-hidden="true">
            {isImporting ? t('delivery.importingShort') : valueText}
          </span>
        </>
      )}
    </ProgressBar>
  );
}

/**
 * Account copies from the company on their way in, as quiet rows under the accounts: a ring
 * that fills while one downloads, then a spinner while it imports. Each row leaves when its
 * copy is in, or failed; a toast says which.
 */
export function DeliveryProgress() {
  const deliveries = useDeliveries();
  return deliveries.map((delivery) => (
    <li key={delivery.id}>
      <DeliveryRow delivery={delivery} />
    </li>
  ));
}
