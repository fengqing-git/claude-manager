import { ArrowDownUp, Cpu, HardDrive, MemoryStick } from 'lucide-react';
import { type ReactNode, useEffect, useRef, useState } from 'react';
import { Button as AriaButton, Toolbar } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useInstanceUsage, useTraffic } from '@/ipc/queries';
import type { InstanceView } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import { Popover } from '@/ui/Popover';
import { Tooltip } from '@/ui/Tooltip';
import styles from './MeterCapsule.module.css';
import { MeterDetails } from './MeterDetails';
import { MeterLine } from './MeterLine';
import type { MeterDensity } from './useMeterDensity';
import { type MeterKey, useMeters } from './useMeters';

const ICONS: Record<MeterKey, ReactNode> = {
  cpu: <Cpu />,
  memory: <MemoryStick />,
  disk: <HardDrive />,
  network: <ArrowDownUp />,
};

/**
 * A running account's processors, memory, disk and network in one glass capsule: each a short
 * line of the last two minutes and the figure now. Hovering one says more; pressing any opens
 * the details. Readings are only asked for while this is on screen.
 */
export function MeterCapsule({
  view,
  density = 'full',
  className,
}: {
  view: InstanceView;
  density?: MeterDensity;
  className?: string;
}) {
  const { t } = useTranslation();
  const [isOpen, setOpen] = useState(false);
  const anchor = useRef<HTMLDivElement>(null);
  const instance = view.instance.id;
  const { data: reading, refetch } = useInstanceUsage(instance, {
    isWatching: view.status.state.kind === 'running',
    withLinux: isOpen,
  });
  // Opening the details asks at once, now with Linux's own view, rather than at the next tick.
  useEffect(() => {
    if (isOpen) void refetch();
  }, [isOpen, refetch]);
  // A header too narrow for the capsule leaves the details nothing to hang from.
  useEffect(() => {
    if (density === 'none') setOpen(false);
  }, [density]);
  const traffic = useTraffic(instance);
  const meters = useMeters(reading, traffic);

  return (
    <>
      <Toolbar
        ref={anchor}
        aria-label={t('meters.label')}
        className={classNames(styles.capsule, className)}
        data-meter-capsule
        data-density={density}
        data-open={isOpen || undefined}
      >
        {meters.map((meter) => (
          <Tooltip key={meter.key} content={meter.summary} isDisabled={isOpen}>
            <AriaButton
              className={styles.meter}
              data-meter={meter.key}
              data-tone={meter.isNearlyFull ? 'warn' : undefined}
              data-quiet={meter.isQuiet || undefined}
              aria-label={meter.summary}
              aria-haspopup="dialog"
              aria-expanded={isOpen}
              onPress={() => setOpen(true)}
            >
              {meter.level !== null && (
                <span
                  className={styles.level}
                  data-tone={meter.isLevelNearlyFull ? 'warn' : undefined}
                  aria-hidden="true"
                >
                  <span style={{ height: `${meter.level * 100}%` }} />
                </span>
              )}
              <span className={styles.icon} aria-hidden="true">
                {ICONS[meter.key]}
              </span>
              <span className={styles.label} aria-hidden="true">
                {meter.label}
              </span>
              <MeterLine
                values={meter.line}
                capacity={meter.capacity}
                scale={meter.scale}
                height={14}
                className={styles.line}
              />
              <span className={styles.figure} aria-hidden="true">
                <span className={styles.value}>{meter.value ?? t('meters.unknown')}</span>
                <span className={styles.unit}>{meter.unit}</span>
              </span>
            </AriaButton>
          </Tooltip>
        ))}
      </Toolbar>
      <Popover
        triggerRef={anchor}
        isOpen={isOpen}
        onOpenChange={setOpen}
        placement="bottom end"
        aria-label={t('meters.details')}
        className={styles.popover}
      >
        <MeterDetails reading={reading} traffic={traffic} meters={meters} />
      </Popover>
    </>
  );
}
