import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import type { FeedbackItem, InstanceView } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { groupTitle, ItemDetail, itemTitle } from './AttachmentList';
import { type AttachmentGroup, groupItems } from './attachments';
import styles from './SentFileList.module.css';

/** The cleaned files a report carried, by group, as the report form lists them. Read-only. */
export function SentFileList({
  items,
  instances,
}: {
  items: readonly FeedbackItem[];
  instances: readonly InstanceView[];
}) {
  return (
    <div className={styles.groups}>
      {groupItems(items).map((group) => (
        <Group key={group.key} group={group} instances={instances} />
      ))}
    </div>
  );
}

function Group({
  group,
  instances,
}: {
  group: AttachmentGroup;
  instances: readonly InstanceView[];
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const headingId = useId();
  const size = group.items.reduce((sum, item) => sum + item.size, 0);
  return (
    <section className={styles.group} aria-labelledby={headingId}>
      <div className={styles.header}>
        <h4 id={headingId} className={styles.title}>
          {groupTitle(group, instances, t)}
        </h4>
        <span className={styles.size}>{format.bytes(size)}</span>
      </div>
      <ul className={styles.items}>
        {group.items.map((item) => (
          <li key={item.name} className={styles.item}>
            <span className={styles.text}>
              <span>{itemTitle(item, t)}</span>
              <ItemDetail item={item} />
            </span>
            <span className={styles.size}>{format.bytes(item.size)}</span>
          </li>
        ))}
      </ul>
    </section>
  );
}
