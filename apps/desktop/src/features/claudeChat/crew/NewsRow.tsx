import { ChevronRight, Handshake } from 'lucide-react';
import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Collapse } from '@/lib/motion/Collapse';
import styles from './NewsRow.module.css';
import { newsBody } from './news';

/** What the program told 監工 of its tasks: one quiet line, its words on request. */
export function NewsRow({
  id,
  text,
  isNew = false,
}: {
  id: string;
  text: string;
  isNew?: boolean;
}) {
  const { t } = useTranslation();
  const panel = useId();
  const [isOpen, setIsOpen] = useState(false);
  return (
    <div className={styles.news} data-item-id={id} data-arrived={isNew || undefined}>
      <button
        type="button"
        className={styles.head}
        aria-expanded={isOpen}
        aria-controls={panel}
        onClick={() => setIsOpen(!isOpen)}
      >
        <Handshake size={14} strokeWidth={1.8} aria-hidden="true" />
        {t('crew.lead.news')}
        <ChevronRight
          size={13}
          strokeWidth={2}
          className={styles.chevron}
          data-open={isOpen || undefined}
          aria-hidden="true"
        />
      </button>
      <div id={panel}>
        <Collapse isOpen={isOpen}>
          <p className={styles.body}>{newsBody(text)}</p>
        </Collapse>
      </div>
    </div>
  );
}
