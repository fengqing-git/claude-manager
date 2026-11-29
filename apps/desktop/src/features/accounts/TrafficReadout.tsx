import { ArrowDown, ArrowUp } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useTraffic } from '@/ipc/queries';
import { isIdle } from '@/ipc/traffic';
import type { InstanceId } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { classNames } from '@/ui/classNames';
import styles from './TrafficReadout.module.css';

export interface TrafficReadoutProps {
  instance: InstanceId;
  className?: string;
}

/**
 * A running account's live network use, ↑ out and ↓ in, with the totals since it started in
 * the tooltip. Quiet for a few seconds, it settles at zero in a softer color instead of
 * flickering through the keep-alives; nothing shows before the first sample.
 */
export function TrafficReadout({ instance, className }: TrafficReadoutProps) {
  const { t } = useTranslation();
  const format = useFormat();
  const reading = useTraffic(instance);
  if (!reading) return null;

  const idle = isIdle(reading);
  const { up, down, sent, received } = reading.sample;
  const totals = t('traffic.totals', {
    sent: format.trafficTotal(sent),
    received: format.trafficTotal(received),
  });
  const rates = [
    { direction: 'up', label: t('traffic.up'), icon: <ArrowUp />, rate: idle ? 0 : up },
    { direction: 'down', label: t('traffic.down'), icon: <ArrowDown />, rate: idle ? 0 : down },
  ] as const;

  return (
    <div
      className={classNames(styles.readout, className)}
      data-idle={idle || undefined}
      title={totals}
    >
      {rates.map(({ direction, label, icon, rate }) => {
        const { value, unit } = format.trafficRate(rate);
        return (
          <span key={direction} className={styles.rate} data-direction={direction}>
            <span className={styles.glyph} aria-hidden="true">
              {icon}
            </span>
            <span className="visually-hidden">{label} </span>
            <span className={styles.value}>{value}</span>
            <span className={styles.unit}>{unit}</span>
          </span>
        );
      })}
      <span className="visually-hidden">{totals}</span>
    </div>
  );
}
