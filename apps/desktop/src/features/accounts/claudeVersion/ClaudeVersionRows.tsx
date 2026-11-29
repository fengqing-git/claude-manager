import { type ReactNode, useId } from 'react';
import { useTranslation } from 'react-i18next';
import { isComposing } from '@/features/claudeChat/kit/isComposing';
import { classNames } from '@/ui/classNames';
import { Select, SelectItem } from '@/ui/Select';
import { SettingsRow } from '@/ui/SettingsGroup';
import { TextField } from '@/ui/TextField';
import fields from '../fields.module.css';
import styles from './claudeVersion.module.css';

export type ClaudeVersionChoice = 'latest' | 'pinned';

export interface ClaudeVersionRowsProps {
  label: string;
  choice: ClaudeVersionChoice;
  onChoiceChange: (choice: ClaudeVersionChoice) => void;
  /** A line under the choice's label, such as when a change applies. */
  choiceDescription?: ReactNode;
  text: string;
  onTextChange: (text: string) => void;
  /** The field is left or Enter is pressed. */
  onCommit?: () => void;
  /** Esc puts back what was saved. */
  onRevert?: () => void;
  errorMessage?: string;
  placeholder: string;
  size?: 'regular' | 'large';
}

/**
 * The latest release or one version to hold Claude Code to, as rows of a `SettingsGroup`:
 * the choice, then the version's own field once a version is to be named.
 */
export function ClaudeVersionRows({
  label,
  choice,
  onChoiceChange,
  choiceDescription,
  text,
  onTextChange,
  onCommit,
  onRevert,
  errorMessage,
  placeholder,
  size = 'regular',
}: ClaudeVersionRowsProps) {
  const { t } = useTranslation();
  const choiceId = useId();
  const choiceDescriptionId = useId();
  const numberId = useId();
  const noteId = useId();
  return (
    <>
      <SettingsRow
        label={label}
        labelId={choiceId}
        description={choiceDescription && <span className={styles.note}>{choiceDescription}</span>}
        descriptionId={choiceDescription ? choiceDescriptionId : undefined}
      >
        <Select<ClaudeVersionChoice>
          aria-labelledby={choiceId}
          aria-describedby={choiceDescription ? choiceDescriptionId : undefined}
          value={choice}
          onChange={(next) => {
            if (next !== choice) onChoiceChange(next);
          }}
          className={fields.control}
        >
          <SelectItem id="latest">{t('accountForm.claudeVersion.latest')}</SelectItem>
          <SelectItem id="pinned">{t('accountForm.claudeVersion.pinned')}</SelectItem>
        </Select>
      </SettingsRow>
      {choice === 'pinned' && (
        <SettingsRow
          label={t('accountForm.claudeVersion.number')}
          labelId={numberId}
          description={
            <span className={styles.note}>{t('accountForm.claudeVersion.pinnedNote')}</span>
          }
          descriptionId={noteId}
          className={classNames(fields.fieldRow, styles.revealed)}
        >
          <TextField
            aria-labelledby={numberId}
            aria-describedby={noteId}
            value={text}
            placeholder={placeholder}
            errorMessage={errorMessage}
            isInvalid={Boolean(errorMessage)}
            onChange={onTextChange}
            onBlur={onCommit}
            onKeyDown={(event) => {
              // Enter and Esc in an input method's candidate belong to the input method.
              if (isComposing(event)) return;
              if (event.key === 'Escape' && onRevert) {
                onRevert();
                return;
              }
              if (event.key === 'Enter') onCommit?.();
              // Enter still submits a form around it; Esc still closes the sheet.
              event.continuePropagation();
            }}
            inputMode="decimal"
            autoComplete="off"
            spellCheck="false"
            maxLength={32}
            size={size}
            className={classNames(fields.control, styles.number)}
          />
        </SettingsRow>
      )}
    </>
  );
}
