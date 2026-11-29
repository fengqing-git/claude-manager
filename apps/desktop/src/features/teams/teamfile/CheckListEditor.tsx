import { type KeyboardEvent, useId } from 'react';
import { Button, Input, Label, Text, TextArea, TextField } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { classNames } from '@/ui/classNames';
import type { EditorIssue } from '../settings/projects/checkListDraft';
import { type CheckDraft, type CheckField, ISSUE_FIELD } from '../settings/projects/checkListModel';
import styles from './CheckListEditor.module.css';
import { CheckSentence, type CheckSettings } from './CheckListPicks';
import fileStyles from './TeamFile.module.css';

/** Typed exactly as given: no quote or spelling substitution touches a command or an id. */
const PLAIN_TYPING = {
  spellCheck: false,
  autoCorrect: 'off',
  autoCapitalize: 'off',
  autoComplete: 'off',
} as const;

/**
 * A check being added or changed: its name, id and command as fields, and the sentence of when,
 * where and how long. Enter in a one-line field or ⌘/Ctrl Enter anywhere keeps it; Escape drops
 * the edit and leaves the sheet open.
 */
export function CheckListEditor({
  title,
  draft,
  idValue,
  idPlaceholder,
  idNote,
  isIdFixed,
  isNew,
  issues,
  refusal,
  isSaving,
  onChange,
  onIdChange,
  onSave,
  onCancel,
}: {
  title: string;
  draft: CheckDraft;
  idValue: string;
  idPlaceholder: string;
  /** What the id field says under it: what an id is for, or what changing it does. */
  idNote: string;
  isIdFixed: boolean;
  isNew: boolean;
  issues: readonly EditorIssue[];
  /** The daemon's word on this check, when it refused it. */
  refusal: string | null;
  isSaving: boolean;
  onChange: (change: Partial<CheckDraft>) => void;
  onIdChange: (id: string) => void;
  onSave: () => void;
  onCancel: () => void;
}) {
  const { t } = useTranslation();
  const titleId = useId();
  const key = 'teamsSettings.file.checkList';
  const messages = (field: CheckField) =>
    issues
      .filter((one) => ISSUE_FIELD[one.issue] === field)
      .map((one) => t(`${key}.problem.${one.issue}`, one.values));
  const fieldError = (field: CheckField) => {
    const words = messages(field);
    return words.length > 0 ? (
      <Text slot="errorMessage" className={styles.fieldError}>
        {words.join(' ')}
      </Text>
    ) : null;
  };
  const settingsWords = [...messages('timeout'), ...messages('when')];

  const keys = (event: KeyboardEvent<HTMLFieldSetElement>) => {
    const target = event.target as HTMLElement;
    // A menu inside answers its own keys; a word still being composed is not a command.
    if (target.closest('[role="menu"]') || event.nativeEvent.isComposing) return;
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      onCancel();
    } else if (
      event.key === 'Enter' &&
      (event.metaKey || event.ctrlKey || target instanceof HTMLInputElement)
    ) {
      event.preventDefault();
      onSave();
    }
  };

  const settings: CheckSettings = {
    when: draft.when,
    place: draft.place,
    timeoutMinutes: draft.timeoutMinutes,
  };

  return (
    <fieldset
      className={styles.editor}
      aria-labelledby={titleId}
      data-new={isNew || undefined}
      onKeyDown={keys}
    >
      <p id={titleId} className={styles.editorTitle}>
        {title}
      </p>
      <div className={styles.fields}>
        <TextField
          className={styles.field}
          value={draft.name}
          onChange={(name) => onChange({ name })}
          isInvalid={messages('name').length > 0 || undefined}
        >
          <Label className={styles.label}>{t(`${key}.editor.name`)}</Label>
          <Input
            className={styles.input}
            placeholder={t(`${key}.editor.namePlaceholder`)}
            autoFocus
          />
          {fieldError('name') ?? (
            <Text slot="description" className={styles.fieldHint}>
              {t(`${key}.editor.nameHint`)}
            </Text>
          )}
        </TextField>
        <TextField
          className={styles.field}
          value={idValue}
          onChange={onIdChange}
          isReadOnly={isIdFixed}
          isInvalid={messages('id').length > 0 || undefined}
        >
          <Label className={styles.label}>{t(`${key}.editor.id`)}</Label>
          <Input
            className={classNames(styles.input, styles.mono)}
            placeholder={idPlaceholder}
            {...PLAIN_TYPING}
          />
          {fieldError('id') ?? (
            <Text slot="description" className={styles.fieldHint}>
              {idNote}
            </Text>
          )}
        </TextField>
      </div>
      <TextField
        className={styles.field}
        value={draft.command}
        onChange={(command) => onChange({ command })}
        isInvalid={messages('command').length > 0 || undefined}
      >
        <Label className={styles.label}>{t(`${key}.editor.command`)}</Label>
        <TextArea
          className={classNames(styles.input, styles.mono, styles.area)}
          placeholder={t(`${key}.editor.commandPlaceholder`)}
          rows={Math.min(8, Math.max(2, draft.command.split('\n').length + 1))}
          {...PLAIN_TYPING}
        />
        {fieldError('command') ?? (
          <Text slot="description" className={styles.fieldHint}>
            {t(`${key}.editor.commandHint`)}
          </Text>
        )}
      </TextField>
      <CheckSentence
        name={draft.name.trim() || idValue || idPlaceholder}
        value={settings}
        onChange={(change) => onChange(change)}
      />
      {settingsWords.length > 0 && (
        <p className={fileStyles.danger} role="alert">
          {settingsWords.join(' ')}
        </p>
      )}
      {refusal && (
        <p className={fileStyles.danger} role="alert">
          {refusal}
        </p>
      )}
      <div className={styles.editorActions}>
        <Button className={fileStyles.smallButton} onPress={onCancel}>
          {t('common.cancel')}
        </Button>
        <Button className={fileStyles.primarySmall} isDisabled={isSaving} onPress={onSave}>
          {isNew ? t(`${key}.editor.add`) : t('common.save')}
        </Button>
      </div>
    </fieldset>
  );
}
