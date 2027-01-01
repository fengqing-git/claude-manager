import { useEffect, useId, useRef } from 'react';
import { useCardDraft } from '../cardDraft/cardDraftStore';
import { isComposing } from '../kit/isComposing';
import styles from '../PermissionCard.module.css';

/** The words a refusal can go with, and whether their field is open: both kept with the card. */
export function useRefusalNote(tabId: string, cardId: string) {
  const [isOpen = false, setIsOpen] = useCardDraft(tabId, cardId, 'isNoting');
  const [text = '', setText] = useCardDraft(tabId, cardId, 'note');
  const field = useRef<HTMLInputElement>(null);
  const wasOpen = useRef(isOpen);

  // A card shown again with its field still open leaves the caret where the person is.
  useEffect(() => {
    if (isOpen && !wasOpen.current) field.current?.focus({ preventScroll: true });
    wasOpen.current = isOpen;
  }, [isOpen]);

  return { isOpen, setIsOpen, text, setText, words: text.trim() || undefined, field };
}

/** The field for those words: Enter refuses with them, Esc goes back to the card's own choices. */
export function RefusalField({
  note,
  label,
  placeholder,
  hint,
  onSend,
}: {
  note: ReturnType<typeof useRefusalNote>;
  label: string;
  placeholder: string;
  /** What becomes of the words, where that is more than the agent hearing them. */
  hint?: string | undefined;
  onSend: () => void;
}) {
  const hintId = useId();
  const field = (
    <label className={styles.field}>
      <span className={styles.fieldLabel}>{label}</span>
      <input
        ref={note.field}
        className={styles.input}
        value={note.text}
        maxLength={2000}
        placeholder={placeholder}
        aria-describedby={hint ? hintId : undefined}
        onChange={(event) => note.setText(event.target.value)}
        onKeyDown={(event) => {
          if (isComposing(event)) return;
          if (event.key === 'Enter') {
            event.preventDefault();
            onSend();
          } else if (event.key === 'Escape') {
            event.preventDefault();
            note.setIsOpen(false);
          }
        }}
      />
    </label>
  );
  if (!hint) return field;
  return (
    <>
      {field}
      <p id={hintId} className={styles.fieldNote}>
        {hint}
      </p>
    </>
  );
}
