import { TriangleAlert } from 'lucide-react';
import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import type { CrewMachine, CrewMachineEntry, CrewMachines } from '@/ipc/types';
import { spacedName, tightenPunctuation } from '@/lib/quotes';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { useWhen } from '../useWhen';
import styles from './Machines.module.css';
import { TaskLink } from './TaskLink';
import type { TaskName } from './useTaskNames';

interface Names {
  nameOf: (task: string | undefined) => TaskName | undefined;
  onOpen: (goal: string, task: string) => void;
}

function Machine({ machine, now, nameOf, onOpen }: { machine: CrewMachine; now: number } & Names) {
  const { t } = useTranslation();
  const format = useFormat();
  const busy = machine.running.length;
  const standing =
    busy === 0
      ? t('crewPanels.machines.idle')
      : machine.slots
        ? t('crewPanels.machines.busy', { running: busy, slots: machine.slots })
        : t('crewPanels.machines.running', { count: busy });
  // A command may list one label twice, so the place in its list is part of the key.
  const listed = (entries: readonly CrewMachineEntry[], isQueued: boolean) =>
    entries.map((entry, index) => ({ ...entry, isQueued, key: `${isQueued}:${index}` }));
  const entries = [...listed(machine.running, false), ...listed(machine.queued, true)];
  return (
    <li className={styles.machine}>
      <div className={styles.machineHead}>
        <span className={styles.machineDot} data-busy={busy > 0 || undefined} aria-hidden="true" />
        <span className={styles.who}>{machine.name}</span>
        <span className={styles.standing}>{standing}</span>
      </div>
      {entries.length > 0 && (
        <ul className={styles.entries}>
          {entries.map((entry) => (
            <li key={entry.key} className={styles.line} data-queued={entry.isQueued || undefined}>
              <span className={styles.entry}>
                <span className={styles.entryLabel}>{entry.label}</span>
                <TaskLink task={entry.task} name={nameOf(entry.task)} onOpen={onOpen} />
              </span>
              <span className={styles.since}>
                {entry.isQueued
                  ? t('crewPanels.machines.queue')
                  : entry.since &&
                    tightenPunctuation(
                      t('crewPanels.machines.for', {
                        time: spacedName(format.duration(now - Date.parse(entry.since))),
                      }),
                    )}
              </span>
            </li>
          ))}
        </ul>
      )}
    </li>
  );
}

/** The build and test machines the project's status command reports. */
export function OtherMachines({
  data,
  now,
  nameOf,
  onOpen,
  onEdit,
}: { data: CrewMachines; now: number; onEdit: () => void } & Names) {
  const { t } = useTranslation();
  const when = useWhen();
  const titleId = useId();
  return (
    <section className={styles.section} aria-labelledby={titleId}>
      <div className={styles.head}>
        <h3 id={titleId} className={styles.title}>
          {t('crewPanels.machines.others')}
        </h3>
        {data.hasCommand && (
          <>
            {data.checkedAt && (
              <span className={styles.checked}>
                {t('crewPanels.machines.checked', { time: when.clock(data.checkedAt) })}
              </span>
            )}
            <Button size="small" variant="plain" aria-haspopup="dialog" onPress={onEdit}>
              {t('crewPanels.machines.editCommand')}
            </Button>
          </>
        )}
      </div>
      {!data.hasCommand ? (
        <div className={styles.invite}>
          <p>{t('crewPanels.machines.noCommand')}</p>
          <Button size="small" aria-haspopup="dialog" onPress={onEdit}>
            {t('crewPanels.machines.setUp')}
          </Button>
        </div>
      ) : (
        <>
          {data.problem && (
            <div className={styles.problem} role="status">
              <TriangleAlert aria-hidden="true" />
              <div>
                <p>{t('crewPanels.machines.problem')}</p>
                <p className={styles.problemDetail}>{data.problem}</p>
              </div>
            </div>
          )}
          {data.machines.length > 0 ? (
            <ul className={styles.machines}>
              {data.machines.map((machine) => (
                <Machine
                  key={machine.name}
                  machine={machine}
                  now={now}
                  nameOf={nameOf}
                  onOpen={onOpen}
                />
              ))}
            </ul>
          ) : (
            !data.problem && <p className={styles.none}>{t('crewPanels.machines.none')}</p>
          )}
        </>
      )}
    </section>
  );
}
