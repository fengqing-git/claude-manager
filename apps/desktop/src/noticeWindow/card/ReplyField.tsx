import { ArrowUp } from 'lucide-react';
import { type KeyboardEvent, useEffect, useRef } from 'react';
import { isComposing } from '@/features/claudeChat/kit/isComposing';
import { Spinner } from '@/ui/Spinner';
import styles from './ReplyField.module.css';

export interface ReplyFieldProps {
  label: string;
  placeholder: string;
  value: string;
  isReadOnly?: boolean;
  /** What is typed is on its way. */
  isBusy?: boolean;
  /** Names the arrow that sends. Without one, Return still does what the row's button says. */
  sendLabel?: string;
  onType: (text: string) => void;
  /** Return, or the arrow; never with nothing typed. */
  onSend: () => void;
  onKeyboard: (isWanted: boolean) => void;
}

/** One line that grows with what is typed. The window has the keyboard only while in here. */
export function ReplyField({
  label,
  placeholder,
  value,
  isReadOnly = false,
  isBusy = false,
  sendLabel,
  onType,
  onSend,
  onKeyboard,
}: ReplyFieldProps) {
  const isTyped = value.trim() !== '';
  const input = useRef<HTMLTextAreaElement>(null);
  // Sent, or about to be: whoever typed it goes on with what they were doing.
  useEffect(() => {
    if (isReadOnly) input.current?.blur();
  }, [isReadOnly]);
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key !== 'Enter' || event.shiftKey || isComposing(event)) return;
    event.preventDefault();
    if (isTyped && !isReadOnly && !event.repeat) onSend();
  };
  return (
    <span className={styles.field} data-readonly={isReadOnly || undefined}>
      <span className={styles.grow} data-value={value}>
        <textarea
          ref={input}
          className={styles.input}
          rows={1}
          aria-label={label}
          placeholder={placeholder}
          value={value}
          readOnly={isReadOnly}
          data-stop=""
          onPointerDown={() => !isReadOnly && onKeyboard(true)}
          onFocus={() => !isReadOnly && onKeyboard(true)}
          onBlur={(event) => {
            // Another app took the keyboard by itself, or the focus only moves along in here.
            if (event.relatedTarget === null && document.hasFocus()) onKeyboard(false);
          }}
          onChange={(event) => onType(event.target.value)}
          onKeyDown={onKeyDown}
        />
      </span>
      {isBusy && <Spinner size="small" className={styles.busy} />}
      {sendLabel !== undefined && isTyped && !isReadOnly && (
        <button type="button" className={styles.send} aria-label={sendLabel} onClick={onSend}>
          <ArrowUp size={14} strokeWidth={2.6} aria-hidden="true" />
        </button>
      )}
    </span>
  );
}
