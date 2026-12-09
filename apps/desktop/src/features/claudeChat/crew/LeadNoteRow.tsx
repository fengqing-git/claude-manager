import { Info } from 'lucide-react';
import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Collapse } from '@/lib/motion/Collapse';
import { nestQuotes, wrapperIn } from '@/lib/quotes';
import type { LeadNoteKind, OpenedBy } from './leadNotes';
import styles from './NewsRow.module.css';
import { OpenedBrief } from './OpenedBrief';

/**
 * What the program told 駕駛員 as it took a goal up: one quiet line, what it means on request. A goal
 * another goal's 駕駛員 opened has the brief that 駕駛員 wrote under its line.
 */
export function LeadNoteRow({
  id,
  kind,
  opened,
}: {
  id?: string;
  kind: LeadNoteKind;
  /** With an `opened` note. */
  opened?: OpenedBy | undefined;
}) {
  const { t } = useTranslation();
  const panel = useId();
  const [isOpen, setIsOpen] = useState(false);
  const title = opened?.title || t('crew.goals.untitled');
  const from = opened ? nestQuotes(title, wrapperIn(t('crew.lead.note.opened', { from: '' }))) : '';
  return (
    <div className={styles.news} data-item-id={id} data-lead-note={kind}>
      <button
        type="button"
        className={styles.head}
        aria-expanded={isOpen}
        aria-controls={panel}
        onClick={() => setIsOpen(!isOpen)}
      >
        {t(`crew.lead.note.${kind}`, { from })}
        <Info size={13} strokeWidth={2} aria-hidden="true" />
      </button>
      <div id={panel}>
        <Collapse isOpen={isOpen}>
          <p className={styles.body}>{t(`crew.lead.note.${kind}Body`)}</p>
        </Collapse>
      </div>
      {opened && opened.brief !== '' && <OpenedBrief text={opened.brief} />}
    </div>
  );
}
