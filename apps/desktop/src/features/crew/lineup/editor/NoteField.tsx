import { useState } from 'react';
import { TextArea, TextField } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewMember } from '@/ipc/types';
import { charLength, MAX_NOTE_CHARS } from '../model/limits';
import styles from './MainPanel.module.css';
import { useTyping } from './useTyping';

/** What 駕駛員 should know about the card, kept as it is typed. */
export function NoteField({
  member,
  onNote,
}: {
  member: CrewMember;
  onNote: (note: string | undefined) => void;
}) {
  const { t } = useTranslation();
  const [draft, setDraft] = useState<string | null>(null);
  const value = draft ?? member.note ?? '';
  const length = charLength(value.trim());
  const isLong = length > MAX_NOTE_CHARS;
  const { typed, composition } = useTyping((next) => {
    if (charLength(next.trim()) <= MAX_NOTE_CHARS) onNote(next.trim() || undefined);
  });
  return (
    <TextField
      aria-label={t('crewLineup.editor.note')}
      value={value}
      isInvalid={isLong}
      className={styles.noteField}
      onChange={(next) => {
        setDraft(next);
        typed(next);
      }}
      onBlur={() => {
        if (!isLong) setDraft(null);
      }}
    >
      <TextArea
        rows={2}
        className={styles.note}
        placeholder={t('crewLineup.editor.notePlaceholder')}
        {...composition}
      />
      {length > MAX_NOTE_CHARS * 0.8 && (
        <span className={styles.noteCount} data-over={isLong || undefined}>
          {length}/{MAX_NOTE_CHARS}
        </span>
      )}
    </TextField>
  );
}
