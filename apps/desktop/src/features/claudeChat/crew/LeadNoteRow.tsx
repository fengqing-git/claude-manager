import { Info } from 'lucide-react';
import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Collapse } from '@/lib/motion/Collapse';
import type { LeadNoteKind } from './leadNotes';
import styles from './NewsRow.module.css';

/** What the program told 監工 as it took a goal up: one quiet line, what it means on request. */
export function LeadNoteRow({ id, kind }: { id?: string; kind: LeadNoteKind }) {
  const { t } = useTranslation();
  const panel = useId();
  const [isOpen, setIsOpen] = useState(false);
  return (
    <div className={styles.news} data-item-id={id} data-lead-note={kind}>
      <button
        type="button"
        className={styles.head}
        aria-expanded={isOpen}
        aria-controls={panel}
        onClick={() => setIsOpen(!isOpen)}
      >
        {t(`crew.lead.note.${kind}`)}
        <Info size={13} strokeWidth={2} aria-hidden="true" />
      </button>
      <div id={panel}>
        <Collapse isOpen={isOpen}>
          <p className={styles.body}>{t(`crew.lead.note.${kind}Body`)}</p>
        </Collapse>
      </div>
    </div>
  );
}
