import { Plus, X } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { Button } from '@/ui/Button';
import { fieldStyles } from '@/ui/FieldParts';
import { IconButton } from '@/ui/IconButton';
import { SecureField } from '@/ui/SecureField';
import { TextField } from '@/ui/TextField';
import styles from './KeyValueRows.module.css';
import { type KeyValueRow, newRow, type RowErrors } from './useMcpDraft';

export interface KeyValueRowsProps {
  legend: string;
  rows: KeyValueRow[];
  onChange: (rows: KeyValueRow[]) => void;
  errors: Record<string, RowErrors>;
  addLabel: string;
  keyPlaceholder: string;
  columns: { key: string; value: string };
  /** Accessible names for row `index` (from 1): its name, its value, and its remove button. */
  labels: (index: number) => { key: string; value: string; remove: string };
}

/** Name and secret value pairs, such as environment variables or headers. */
export function KeyValueRows({
  legend,
  rows,
  onChange,
  errors,
  addLabel,
  keyPlaceholder,
  columns,
  labels,
}: KeyValueRowsProps) {
  const group = useRef<HTMLFieldSetElement>(null);
  const keyInputs = useRef(new Map<string, HTMLInputElement>());
  // Where focus goes after the rows change: a row's name field, or the add button.
  const [focusTarget, setFocusTarget] = useState<string | null>(null);

  useEffect(() => {
    if (focusTarget === null) return;
    const input = keyInputs.current.get(focusTarget);
    if (input) input.focus();
    else group.current?.querySelector<HTMLElement>(`.${styles.add}`)?.focus();
    setFocusTarget(null);
  }, [focusTarget]);

  const update = (id: string, patch: Partial<KeyValueRow>) =>
    onChange(rows.map((row) => (row.id === id ? { ...row, ...patch } : row)));

  const add = () => {
    const row = newRow();
    onChange([...rows, row]);
    setFocusTarget(row.id);
  };

  const remove = (index: number) => {
    const next = rows.filter((_, position) => position !== index);
    onChange(next);
    setFocusTarget(next[index]?.id ?? next[index - 1]?.id ?? '');
  };

  return (
    <fieldset ref={group} className={styles.group}>
      <legend className={fieldStyles.label}>{legend}</legend>
      {rows.length > 0 && (
        <div className={styles.rows}>
          <div className={styles.columns} aria-hidden="true">
            <span>{columns.key}</span>
            <span>{columns.value}</span>
          </div>
          {rows.map((row, index) => {
            const text = labels(index + 1);
            return (
              <div key={row.id} className={styles.row}>
                <TextField
                  aria-label={text.key}
                  value={row.key}
                  onChange={(key) => update(row.id, { key })}
                  placeholder={keyPlaceholder}
                  errorMessage={errors[row.id]?.key}
                  isMono
                  autoComplete="off"
                  spellCheck="false"
                  inputRef={(input) => {
                    if (input) keyInputs.current.set(row.id, input);
                    else keyInputs.current.delete(row.id);
                  }}
                />
                <SecureField
                  aria-label={text.value}
                  value={row.value}
                  onChange={(value) => update(row.id, { value })}
                  errorMessage={errors[row.id]?.value}
                  isMono
                />
                <IconButton
                  label={text.remove}
                  icon={<X />}
                  className={styles.remove}
                  onPress={() => remove(index)}
                />
              </div>
            );
          })}
        </div>
      )}
      <Button variant="plain" size="small" icon={<Plus />} className={styles.add} onPress={add}>
        {addLabel}
      </Button>
    </fieldset>
  );
}
