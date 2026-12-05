import { useTranslation } from 'react-i18next';
import { Collapse } from '@/lib/motion/Collapse';
import { useListMotion } from '@/lib/motion/useListMotion';
import { useFormat } from '@/lib/useFormat';
import type { TrayEntry } from '../model/inbox';
import { markOf } from '../model/selection';
import { useScrollEdges } from '../ui/scrollEdges';
import { PickAll } from './GroupHead';
import type { CardSetting } from './inbox/cardSetting';
import { InboxCard } from './inbox/InboxCard';
import styles from './NeedsYouTray.module.css';
import { RailTaskRow } from './RailTaskRow';

/**
 * 「等你決定」: everything of the project that waits for the person, pinned above the groups so
 * it never scrolls out of sight and never folds away; it is gone once nothing waits. A thing with
 * its own answer is a card, a task with nothing else said of it its row.
 */
export function NeedsYouTray({
  entries,
  setting,
}: {
  entries: readonly TrayEntry[];
  setting: CardSetting;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const { selection } = setting;
  const motion = useListMotion(entries, (entry) => entry.key);
  const edges = useScrollEdges('y');
  const name = t('crewRail.groups.you');
  const rows = entries.flatMap((entry) => (entry.kind === 'task' ? [entry.task.id] : []));
  return (
    <Collapse isOpen={entries.length > 0} className={styles.box}>
      <section
        className={styles.tray}
        aria-label={t('crewRail.tray.label', { group: name, count: entries.length })}
      >
        <div className={styles.head}>
          {selection.isOn && rows.length > 0 && (
            <PickAll
              className={styles.check}
              check={{
                label: t('crewRail.select.group', { group: name }),
                mark: markOf(rows, selection.ids),
                onChange: (isSelected) => selection.setMany(rows, isSelected),
              }}
            />
          )}
          <h3 className={styles.title}>
            <span className={styles.dot} aria-hidden="true" />
            {name}
            <span className={styles.count}>{format.number(entries.length)}</span>
          </h3>
        </div>
        <ul ref={edges} className={styles.list} {...motion.listProps}>
          {motion.entries.map((entry) => {
            const one = entry.item;
            return (
              <li key={entry.key} {...motion.rowProps(entry)} data-card-entry={one.kind}>
                {one.kind === 'task' ? (
                  <RailTaskRow task={one.task} setting={setting} isOnCard />
                ) : (
                  <InboxCard item={one.item} task={one.task} setting={setting} />
                )}
              </li>
            );
          })}
        </ul>
      </section>
    </Collapse>
  );
}
