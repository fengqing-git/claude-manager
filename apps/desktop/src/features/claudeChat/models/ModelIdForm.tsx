import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Button } from '@/ui/Button';
import { TextField } from '@/ui/TextField';
import { isModelName } from '../launchMode';
import { isOlder, type ModelChoice, modelName, rowOf } from '../modelCatalog';
import styles from './ModelIdForm.module.css';

/** An id as they are written: that of a model the account has. */
function exampleOf(rows: readonly ModelChoice[]): string | undefined {
  return rows.find((row) => row.model !== undefined)?.model ?? rows.find(isOlder)?.value;
}

/** What an id is called, once it says so: a family being typed does not name a model yet. */
function nameOf(id: string, rows: readonly ModelChoice[]): string | null {
  const listed = rowOf(id, rows)?.name;
  if (listed) return listed;
  const name = modelName(id);
  return name && /\d/.test(name) ? name : null;
}

/** One field for a model's id, as `--model` and `/model` take it. Return uses it. */
export function ModelIdForm({
  rows,
  onPick,
  onCancel,
}: {
  /** What the account's Claude Code offers: an example to go by, and the names of ids. */
  rows: readonly ModelChoice[];
  onPick: (id: string) => void;
  /** Left out where the way back is somewhere else. */
  onCancel?: () => void;
}) {
  const { t } = useTranslation();
  const [draft, setDraft] = useState('');
  // Said once an id was given: nobody is corrected while still typing it.
  const [isRefused, setIsRefused] = useState(false);
  const id = draft.trim();
  const isValid = isModelName(id);
  const name = isValid ? nameOf(id, rows) : null;
  return (
    <form
      noValidate
      className={styles.form}
      onSubmit={(event) => {
        event.preventDefault();
        if (isValid) onPick(id);
        else setIsRefused(id !== '');
      }}
    >
      <TextField
        autoFocus
        isMono
        size="large"
        aria-label={t('chat.model.idLabel')}
        placeholder={exampleOf(rows)}
        value={draft}
        onChange={(next) => {
          setDraft(next);
          if (next.trim() === '') setIsRefused(false);
        }}
        errorMessage={isRefused && !isValid ? t('chat.model.idInvalid') : undefined}
        trailing={
          name && (
            <span aria-hidden="true" className={styles.name}>
              {name}
            </span>
          )
        }
        autoComplete="off"
        autoCorrect="off"
        spellCheck="false"
      />
      <div className={styles.actions}>
        {onCancel && <Button onPress={onCancel}>{t('common.cancel')}</Button>}
        <Button type="submit" variant="primary" isDisabled={id === ''}>
          {t('chat.model.idUse')}
        </Button>
      </div>
    </form>
  );
}
