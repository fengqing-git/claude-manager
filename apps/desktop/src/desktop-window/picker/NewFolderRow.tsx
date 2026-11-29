import { FolderPlus } from 'lucide-react';
import { type FormEvent, type KeyboardEvent, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Button } from '@/ui/Button';
import { TextField } from '@/ui/TextField';
import styles from './NewFolderRow.module.css';

export interface NewFolderRowProps {
  /** Makes the folder; resolves to what to say when it could not be made, else null. */
  onCreate(name: string): Promise<string | null>;
  onCancel(): void;
}

// biome-ignore lint/suspicious/noControlCharactersInRegex: a name never holds them
const UNUSABLE = /[/\\\u0000-\u001f\u007f]/;

/** The name of a folder about to be made, typed in place at the top of the list. */
export function NewFolderRow({ onCreate, onCancel }: NewFolderRowProps) {
  const { t } = useTranslation();
  const [name, setName] = useState(() => t('desktopPicker.newFolder.default'));
  const [problem, setProblem] = useState<string | null>(null);
  const [isPending, setIsPending] = useState(false);
  const input = useRef<HTMLInputElement>(null);

  // The suggested name is selected, so typing replaces it.
  useEffect(() => {
    input.current?.focus();
    input.current?.select();
  }, []);

  const submit = (event?: FormEvent) => {
    event?.preventDefault();
    if (isPending) return;
    const wanted = name.trim();
    if (!wanted) {
      setProblem(t('desktopPicker.newFolder.empty'));
      return;
    }
    if (UNUSABLE.test(wanted) || wanted === '.' || wanted === '..') {
      setProblem(t('desktopPicker.newFolder.invalid'));
      return;
    }
    setIsPending(true);
    void onCreate(wanted).then((failure) => {
      setIsPending(false);
      setProblem(failure);
      if (failure) input.current?.focus();
    });
  };

  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key !== 'Escape') return;
    // Leaves the name, not the picker.
    event.preventDefault();
    event.stopPropagation();
    onCancel();
  };

  return (
    <form className={styles.row} onSubmit={submit} onKeyDown={onKeyDown}>
      <span className={styles.icon} aria-hidden="true">
        <FolderPlus />
      </span>
      <TextField
        aria-label={t('desktopPicker.newFolder.label')}
        value={name}
        onChange={(value) => {
          setName(value);
          setProblem(null);
        }}
        inputRef={input}
        errorMessage={problem ?? undefined}
        isReadOnly={isPending}
        className={styles.field}
      />
      <div className={styles.buttons}>
        <Button variant="plain" size="small" onPress={onCancel} isDisabled={isPending}>
          {t('desktopPicker.newFolder.cancel')}
        </Button>
        <Button variant="primary" size="small" type="submit" isPending={isPending}>
          {t('desktopPicker.newFolder.create')}
        </Button>
      </div>
    </form>
  );
}
