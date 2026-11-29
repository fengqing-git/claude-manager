import { CircleAlert } from 'lucide-react';
import {
  type ClipboardEvent,
  type KeyboardEvent,
  type MouseEvent,
  type ReactNode,
  type Ref,
  useId,
  useImperativeHandle,
  useRef,
  useState,
} from 'react';
import { fieldStyles } from '@/ui/FieldParts';
import styles from './CodeField.module.css';

export const CODE_LENGTH = 6;
const CELLS = Array.from({ length: CODE_LENGTH }, (_, index) => index);

/** The digits of any text, as many as a code holds: 「驗證碼：123 456」 gives 123456. */
export function codeDigits(text: string): string {
  return text.normalize('NFKC').replace(/\D/g, '').slice(0, CODE_LENGTH);
}

export interface CodeFieldHandle {
  focus(options?: { select?: boolean }): void;
}

export interface CodeFieldProps {
  label: string;
  value: string;
  onChange: (value: string) => void;
  /** All six digits were typed or pasted. */
  onComplete?: (value: string) => void;
  /** Beside the cells, such as the send button. */
  trailing?: ReactNode;
  description?: ReactNode;
  errorMessage?: ReactNode;
  isDisabled?: boolean;
  handleRef?: Ref<CodeFieldHandle>;
}

/**
 * Six digits from an email, drawn as six cells over one real input, so typing, pasting, the
 * system's one-time-code suggestion, and screen readers all see a plain text field.
 */
export function CodeField({
  label,
  value,
  onChange,
  onComplete,
  trailing,
  description,
  errorMessage,
  isDisabled,
  handleRef,
}: CodeFieldProps) {
  const id = useId();
  const input = useRef<HTMLInputElement>(null);
  const cells = useRef<(HTMLSpanElement | null)[]>([]);
  const [isFocused, setFocused] = useState(false);
  const [selection, setSelection] = useState({ start: 0, end: 0 });

  useImperativeHandle(handleRef, () => ({
    focus({ select = false } = {}) {
      const element = input.current;
      if (!element) return;
      element.focus();
      if (select) element.setSelectionRange(0, element.value.length);
    },
  }));

  const readSelection = () => {
    const element = input.current;
    if (!element) return;
    setSelection({
      start: element.selectionStart ?? element.value.length,
      end: element.selectionEnd ?? element.value.length,
    });
  };

  const write = (next: string, caret: number) => {
    const digits = codeDigits(next);
    onChange(digits);
    const position = Math.min(caret, digits.length);
    setSelection({ start: position, end: position });
    requestAnimationFrame(() => input.current?.setSelectionRange(position, position));
    if (digits.length === CODE_LENGTH && digits !== value) onComplete?.(digits);
  };

  // A digit replaces the one under the caret, the way codes are corrected.
  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (!/^\d$/.test(event.key) || event.metaKey || event.ctrlKey || event.altKey) return;
    const element = event.currentTarget;
    const start = element.selectionStart ?? value.length;
    const end = element.selectionEnd ?? start;
    event.preventDefault();
    if (start >= CODE_LENGTH) return;
    const next = value.slice(0, start) + event.key + value.slice(end > start ? end : start + 1);
    write(next, start + 1);
  };

  const onPaste = (event: ClipboardEvent<HTMLInputElement>) => {
    const data = event.clipboardData;
    const pasted = codeDigits(data.getData('text/plain') || data.getData('text'));
    event.preventDefault();
    if (!pasted) return;
    if (pasted.length === CODE_LENGTH) {
      write(pasted, CODE_LENGTH);
      return;
    }
    const element = event.currentTarget;
    const start = element.selectionStart ?? value.length;
    const end = element.selectionEnd ?? start;
    write(value.slice(0, start) + pasted + value.slice(end), start + pasted.length);
  };

  // The real input lies over the cells; a click puts the caret at the cell under the pointer.
  const onMouseUp = (event: MouseEvent<HTMLInputElement>) => {
    const index = cells.current.findIndex((cell) => {
      const box = cell?.getBoundingClientRect();
      return box !== undefined && event.clientX >= box.left && event.clientX <= box.right;
    });
    if (index === -1) return;
    const position = Math.min(index, value.length);
    event.currentTarget.setSelectionRange(position, position);
    setSelection({ start: position, end: position });
  };

  const descriptionId = description ? `${id}-description` : undefined;
  const errorId = errorMessage ? `${id}-error` : undefined;
  const describedBy = errorMessage ? errorId : descriptionId;
  const caret = Math.min(selection.start, CODE_LENGTH - 1);
  const hasRange = selection.end > selection.start;

  return (
    <div className={fieldStyles.field}>
      <label htmlFor={id} className={fieldStyles.label}>
        {label}
      </label>
      <div className={styles.row}>
        <div
          className={styles.cells}
          data-focused={isFocused || undefined}
          data-invalid={errorMessage ? true : undefined}
          data-disabled={isDisabled || undefined}
        >
          <input
            ref={input}
            id={id}
            className={styles.input}
            value={value}
            inputMode="numeric"
            autoComplete="one-time-code"
            spellCheck={false}
            disabled={isDisabled}
            aria-invalid={errorMessage ? true : undefined}
            aria-describedby={describedBy}
            onChange={(event) => write(event.target.value, event.target.selectionStart ?? 0)}
            onKeyDown={onKeyDown}
            onPaste={onPaste}
            onMouseUp={onMouseUp}
            onSelect={readSelection}
            onFocus={() => {
              setFocused(true);
              readSelection();
            }}
            onBlur={() => setFocused(false)}
          />
          {CELLS.map((index) => {
            const isSelected = hasRange && index >= selection.start && index < selection.end;
            const isCaret = !hasRange && index === caret;
            return (
              <span
                key={index}
                ref={(cell) => {
                  cells.current[index] = cell;
                }}
                className={styles.cell}
                data-filled={value[index] !== undefined || undefined}
                data-active={(isFocused && (isSelected || isCaret)) || undefined}
                data-selected={(isFocused && isSelected) || undefined}
                aria-hidden="true"
              >
                {value[index] ??
                  (isFocused && isCaret && value.length === index ? (
                    <span className={styles.caret} />
                  ) : null)}
              </span>
            );
          })}
        </div>
        {trailing}
      </div>
      {errorMessage ? (
        <p id={errorId} className={fieldStyles.error}>
          <CircleAlert aria-hidden="true" />
          <span>{errorMessage}</span>
        </p>
      ) : (
        description && (
          <p id={descriptionId} className={fieldStyles.description}>
            {description}
          </p>
        )
      )}
    </div>
  );
}
