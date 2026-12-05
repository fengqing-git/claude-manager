import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { isComposing } from '@/features/claudeChat/kit/isComposing';
import { TextArea } from '@/ui/TextArea';
import { TalkButton } from '../ui/TalkButton';
import styles from './LineNote.module.css';

/** The comment written on a line: the box while writing it, then its words. */
export function LineNote({
  line,
  text,
  isEditing,
  onSave,
  onEdit,
  onRemove,
  onCancel,
}: {
  line: number;
  /** Already saved; undefined for a new one. */
  text: string | undefined;
  isEditing: boolean;
  onSave: (text: string) => void;
  onEdit: () => void;
  onRemove: () => void;
  onCancel: () => void;
}) {
  const { t } = useTranslation();
  if (isEditing) {
    return <Editor line={line} initial={text ?? ''} onSave={onSave} onCancel={onCancel} />;
  }
  return (
    <div className={styles.note}>
      <p className={styles.words}>{text}</p>
      <div className={styles.actions}>
        <TalkButton variant="link" size="small" onPress={onEdit}>
          {t('common.edit')}
        </TalkButton>
        <TalkButton variant="link" size="small" onPress={onRemove}>
          {t('common.delete')}
        </TalkButton>
      </div>
    </div>
  );
}

function Editor({
  line,
  initial,
  onSave,
  onCancel,
}: {
  line: number;
  initial: string;
  onSave: (text: string) => void;
  onCancel: () => void;
}) {
  const { t } = useTranslation();
  const [draft, setDraft] = useState(initial);
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const field = box.current?.querySelector('textarea');
    field?.focus({ preventScroll: true });
    field?.setSelectionRange(field.value.length, field.value.length);
    box.current?.scrollIntoView?.({ block: 'nearest' });
  }, []);
  return (
    <div ref={box} className={styles.editor}>
      <TextArea
        className={styles.field}
        aria-label={t('crewTask.changes.field', { line })}
        placeholder={t('crewTask.changes.placeholder')}
        rows={2}
        value={draft}
        onChange={setDraft}
        onKeyDown={(event) => {
          if (isComposing(event)) return;
          if (event.key === 'Escape') {
            event.preventDefault();
            onCancel();
            return;
          }
          if (event.key !== 'Enter' || event.shiftKey) return;
          event.preventDefault();
          onSave(draft.trim());
        }}
      />
      <div className={styles.actions}>
        <TalkButton size="small" onPress={onCancel}>
          {t('common.cancel')}
        </TalkButton>
        <TalkButton
          size="small"
          variant="primary"
          isDisabled={draft.trim() === '' && initial === ''}
          onPress={() => onSave(draft.trim())}
        >
          {t('crewTask.changes.save')}
        </TalkButton>
      </div>
    </div>
  );
}
