import { ArrowRight } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { Button } from '@/ui/Button';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { Clipped } from '../community/Clipped';
import styles from './UpdateNotesSheet.module.css';

export interface UpdateNotesSheetProps extends ModalProps {
  name: string;
  /** The version this computer has, and the one the update brings. */
  from: string;
  to: string;
  /** What changed, as its publisher wrote it: plain text that may hold line breaks. */
  notes: string;
  /** Installs the update now and closes; without it there is only 「完成」. */
  onUpdate?: () => void;
  /** The update's own button, such as 「立即更新」. */
  updateLabel?: string;
}

/**
 * 這次更新了什麼: the publisher's notes on the version an update brings, kept as they wrote
 * them, with the way to install it right there.
 */
export function UpdateNotesSheet({
  name,
  from,
  to,
  notes,
  onUpdate,
  updateLabel,
  ...props
}: UpdateNotesSheetProps) {
  const { t } = useTranslation();
  return (
    <Sheet
      {...props}
      size="small"
      title={<Clipped>{t('store.updateNotes.title', { name })}</Clipped>}
      description={
        <span className={styles.versions}>
          <span className={styles.version}>{from}</span>
          <ArrowRight aria-hidden="true" />
          <span className="visually-hidden">{t('store.updateNotes.to')}</span>
          <span className={styles.version} data-new>
            {to}
          </span>
        </span>
      }
      footer={(close) => (
        <>
          <Button variant={onUpdate ? 'secondary' : 'primary'} onPress={close}>
            {onUpdate ? t('store.updateNotes.later') : t('common.done')}
          </Button>
          {onUpdate && (
            <Button
              variant="primary"
              onPress={() => {
                onUpdate();
                close();
              }}
            >
              {updateLabel ?? t('store.updateNotes.update')}
            </Button>
          )}
        </>
      )}
    >
      <p className={styles.notes}>{notes}</p>
      <p className={styles.source}>{t('store.updateNotes.source')}</p>
    </Sheet>
  );
}
