import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import type { CrewBuildSlots, CrewSlotUse } from '@/ipc/types';
import { spacedName, tightenPunctuation } from '@/lib/quotes';
import { useFormat } from '@/lib/useFormat';
import styles from './Machines.module.css';
import { TaskLink } from './TaskLink';
import type { TaskName } from './useTaskNames';

interface Names {
  nameOf: (task: string | undefined) => TaskName | undefined;
  onOpen: (goal: string, task: string) => void;
}

function Held({ use, now, nameOf, onOpen }: { use: CrewSlotUse; now: number } & Names) {
  const { t } = useTranslation();
  const format = useFormat();
  return (
    <>
      <span className={styles.who}>{use.name}</span>
      <TaskLink task={use.task} name={nameOf(use.task)} onOpen={onOpen} />
      {use.label && <code className={styles.label}>{use.label}</code>}
      <span className={styles.since}>
        {tightenPunctuation(
          t('crewPanels.machines.for', {
            time: spacedName(format.duration(now - Date.parse(use.since))),
          }),
        )}
      </span>
    </>
  );
}

/** This computer's build slots, which every account's `host` builds share, and who waits. */
export function BuildSlots({
  slots,
  now,
  nameOf,
  onOpen,
}: { slots: CrewBuildSlots; now: number } & Names) {
  const { t } = useTranslation();
  const format = useFormat();
  const titleId = useId();
  const queueId = useId();
  // Slots are alike but for their number; those taken come first.
  const numbers = Array.from(
    { length: Math.max(slots.slots, slots.running.length) },
    (_, index) => index + 1,
  );
  return (
    <section className={styles.section} aria-labelledby={titleId}>
      <div className={styles.head}>
        <h3 id={titleId} className={styles.title}>
          {t('crewPanels.machines.slots')}
        </h3>
      </div>
      <p className={styles.about}>{t('crewPanels.machines.slotsAbout', { count: slots.slots })}</p>
      <ul className={styles.slots}>
        {numbers.map((number) => {
          const use = slots.running[number - 1];
          return (
            <li key={number} className={styles.slot} data-free={use ? undefined : true}>
              <span className="visually-hidden">{t('crewPanels.machines.slot', { number })}</span>
              {use ? (
                <Held use={use} now={now} nameOf={nameOf} onOpen={onOpen} />
              ) : (
                <span className={styles.free}>{t('crewPanels.machines.free')}</span>
              )}
            </li>
          );
        })}
      </ul>
      {slots.queued.length > 0 && (
        <>
          <h4 id={queueId} className={styles.subtitle}>
            {t('crewPanels.machines.queue')}
          </h4>
          <ol className={styles.queue} aria-labelledby={queueId}>
            {slots.queued.map((use, index) => (
              <li key={`${use.name}-${use.since}`}>
                <span className={styles.place} aria-hidden="true">
                  {index + 1}
                </span>
                <span className={styles.entry}>
                  <span className={styles.who}>{use.name}</span>
                  <TaskLink task={use.task} name={nameOf(use.task)} onOpen={onOpen} />
                  {use.label && <code className={styles.label}>{use.label}</code>}
                </span>
                <span className={styles.since}>
                  {tightenPunctuation(
                    t('crewPanels.machines.waited', {
                      time: spacedName(format.duration(now - Date.parse(use.since))),
                    }),
                  )}
                </span>
              </li>
            ))}
          </ol>
        </>
      )}
    </section>
  );
}
