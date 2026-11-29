import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { isIdle, type TrafficReading } from '@/ipc/traffic';
import { shareOf, type UsageReading } from '@/ipc/usage';
import { isWindows } from '@/lib/platform';
import { useFormat } from '@/lib/useFormat';
import styles from './MeterDetails.module.css';
import { MeterLine } from './MeterLine';
import type { Meter, MeterKey } from './useMeters';

/**
 * Each meter at full width: two minutes of its line, the figure, and what it is measured
 * against; Linux's own view of its processors and memory once it has answered.
 */
export function MeterDetails({
  reading,
  traffic,
  meters,
}: {
  reading: UsageReading | undefined;
  traffic: TrafficReading | null;
  meters: Meter[];
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const usage = reading?.usage;
  const linux = usage?.linux ?? null;
  const size = (bytes: number) => {
    const { value, unit } = format.meterSize(bytes);
    return `${value} ${unit}`;
  };
  const rate = (bytes: number) => {
    const { value, unit } = format.trafficRate(bytes);
    return `${value} ${unit}`;
  };
  const isTrafficQuiet = !traffic || isIdle(traffic);
  const fact = (key: string, text: string) => (
    <p key={key} className={styles.fact}>
      {text}
    </p>
  );

  const facts: Record<MeterKey, ReactNode[]> = {
    cpu: usage
      ? [
          fact(
            'cores',
            usage.cpuCores === null
              ? t('meters.ofCpus', { cpus: usage.cpus })
              : t('meters.coresOfCpus', {
                  cores: format.cores(usage.cpuCores),
                  cpus: usage.cpus,
                }),
          ),
          <LinuxFact key="linux">
            {linux?.cpuBusy == null
              ? t('meters.linuxAsking')
              : t('meters.linuxCpu', { percent: format.percent(linux.cpuBusy) })}
          </LinuxFact>,
        ]
      : [],
    memory: usage
      ? [
          fact('limit', t('meters.ofLimit', { limit: size(usage.memoryLimit) })),
          <LinuxFact key="linux">
            {linux
              ? t('meters.linuxMemory', {
                  used: size(linux.memoryUsed),
                  cached: size(linux.memoryCached),
                })
              : t('meters.linuxAsking')}
          </LinuxFact>,
        ]
      : [],
    disk: usage
      ? [
          fact(
            'speed',
            t('meters.readWrite', {
              read: rate(usage.diskRead ?? 0),
              write: rate(usage.diskWrite ?? 0),
            }),
          ),
          <Capacity
            key="space"
            share={shareOf(usage.diskUsed, usage.diskSize)}
            isNearlyFull={meters.some((meter) => meter.isLevelNearlyFull)}
            text={t('meters.diskSpace', {
              used: usage.diskUsed === null ? t('meters.unknown') : size(usage.diskUsed),
              size: size(usage.diskSize),
            })}
          />,
        ]
      : [],
    network: [
      fact(
        'speed',
        t('meters.upDown', {
          up: rate(isTrafficQuiet ? 0 : (traffic?.sample.up ?? 0)),
          down: rate(isTrafficQuiet ? 0 : (traffic?.sample.down ?? 0)),
        }),
      ),
      fact(
        'totals',
        t('traffic.totals', {
          sent: format.trafficTotal(traffic?.sample.sent ?? 0),
          received: format.trafficTotal(traffic?.sample.received ?? 0),
        }),
      ),
    ],
  };

  return (
    <div className={styles.details}>
      <header className={styles.heading}>
        <h2>{t('meters.title')}</h2>
        <span className={styles.cadence}>{t('meters.cadence')}</span>
      </header>
      <dl className={styles.rows}>
        {meters.map((meter) => (
          <div
            key={meter.key}
            className={styles.row}
            data-tone={meter.isNearlyFull ? 'warn' : undefined}
            data-quiet={meter.isQuiet || undefined}
          >
            <dt className={styles.name}>{meter.label}</dt>
            <dd className={styles.body}>
              <div className={styles.top}>
                <MeterLine
                  values={meter.line}
                  capacity={meter.capacity}
                  scale={meter.scale}
                  height={26}
                  className={styles.line}
                />
                <span className={styles.figure}>
                  <span className={styles.value}>{meter.value ?? t('meters.unknown')}</span>
                  <span className={styles.unit}>{meter.unit}</span>
                </span>
              </div>
              {facts[meter.key]}
            </dd>
          </div>
        ))}
      </dl>
      <p className={styles.note}>{t(isWindows() ? 'meters.noteWindows' : 'meters.noteMac')}</p>
    </div>
  );
}

function LinuxFact({ children }: { children: ReactNode }) {
  const { t } = useTranslation();
  return (
    <p className={styles.fact} data-linux>
      <span className={styles.badge}>{t('meters.linux')}</span>
      {children}
    </p>
  );
}

function Capacity({
  share,
  text,
  isNearlyFull,
}: {
  share: number | null;
  text: string;
  isNearlyFull: boolean;
}) {
  return (
    <div className={styles.capacity} data-tone={isNearlyFull ? 'warn' : undefined}>
      <span className={styles.track} aria-hidden="true">
        <span style={{ width: `${(share ?? 0) * 100}%` }} />
      </span>
      <p className={styles.fact}>{text}</p>
    </div>
  );
}
