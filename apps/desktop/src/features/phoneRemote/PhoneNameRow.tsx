import { useQueryClient } from '@tanstack/react-query';
import type { TFunction } from 'i18next';
import { type FormEvent, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { toApiError } from '@/ipc/errors';
import { useDaemonMutation } from '@/ipc/mutations';
import type { ApiError, PairedPhone } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { SettingsRow } from '@/ui/SettingsGroup';
import { TextField } from '@/ui/TextField';
import styles from './PhoneSheet.module.css';
import { phoneNameProblem } from './phoneText';
import { writePhone } from './useRemoteStatus';

const PROBLEMS = {
  empty: 'settings.phone.nameEmpty',
  tooLong: 'settings.phone.nameTooLong',
  control: 'settings.phone.nameControl',
} as const;

/** The daemon's `invalid_name` reasons, said with the same words as the checks here. */
const REFUSALS: Readonly<Record<string, keyof typeof PROBLEMS>> = {
  empty: 'empty',
  too_long: 'tooLong',
  invalid_characters: 'control',
};

function refusalText(refusal: ApiError, t: TFunction): string {
  const problem = refusal.code === 'invalid_name' ? REFUSALS[refusal.params?.reason ?? ''] : null;
  return problem ? t(PROBLEMS[problem]) : describeError(refusal, currentLanguage()).title;
}

export interface PhoneNameRowProps {
  phone: PairedPhone;
  isEditing: boolean;
  onEditingChange: (isEditing: boolean) => void;
}

/**
 * 「名稱」, shown as it reads here and edited in place: Return saves, Esc puts it back. Only this
 * computer's name for the phone changes; the phone is not told.
 */
export function PhoneNameRow({ phone, isEditing, onEditingChange }: PhoneNameRowProps) {
  const { t } = useTranslation();
  const wasEditing = useRef(isEditing);
  // Back from the editor, focus returns to the button that opened it: it mounts focused.
  const isBack = wasEditing.current && !isEditing;
  useEffect(() => {
    wasEditing.current = isEditing;
  }, [isEditing]);

  return (
    <SettingsRow
      label={t('settings.phone.name')}
      layout={isEditing ? 'stacked' : 'inline'}
      className={styles.nameRow}
    >
      {isEditing ? (
        <NameEditor phone={phone} onDone={() => onEditingChange(false)} />
      ) : (
        <>
          <span className={styles.nameValue} title={phone.name}>
            {phone.name}
          </span>
          <Button size="small" autoFocus={isBack} onPress={() => onEditingChange(true)}>
            {t('settings.phone.rename')}
          </Button>
        </>
      )}
    </SettingsRow>
  );
}

function NameEditor({ phone, onDone }: { phone: PairedPhone; onDone: () => void }) {
  const { t } = useTranslation();
  const cache = useQueryClient();
  const [value, setValue] = useState(phone.name);
  const [attempted, setAttempted] = useState(false);
  const [refusal, setRefusal] = useState<ApiError | null>(null);
  const rename = useDaemonMutation('remote.phoneSet', {
    onSuccess: (updated) => {
      writePhone(cache, updated);
      onDone();
    },
    onError: (error) => setRefusal(toApiError(error)),
  });

  const problem = phoneNameProblem(value);
  // Too long or a control character shows at once; an empty name only once saving is tried.
  const shown = problem === 'empty' && !attempted ? null : problem;
  const message = refusal ? refusalText(refusal, t) : shown ? t(PROBLEMS[shown]) : undefined;

  const submit = (event?: FormEvent) => {
    event?.preventDefault();
    setAttempted(true);
    if (problem) return;
    const name = value.trim();
    if (name === phone.name) {
      onDone();
      return;
    }
    rename.mutate({ phone: phone.id, name });
  };

  return (
    <form className={styles.editor} onSubmit={submit}>
      <TextField
        className={styles.nameField}
        aria-label={t('settings.phone.name')}
        value={value}
        onChange={(next) => {
          setValue(next);
          setRefusal(null);
        }}
        onKeyDown={(event) => {
          if (event.key === 'Escape') {
            // Only the editor closes; the sheet stays.
            event.preventDefault();
            event.stopPropagation();
            onDone();
          }
        }}
        errorMessage={message}
        isInvalid={message !== undefined}
        spellCheck="false"
        autoFocus
      />
      <div className={styles.editorActions}>
        <Button size="small" onPress={onDone}>
          {t('common.cancel')}
        </Button>
        <Button size="small" variant="primary" type="submit" isPending={rename.isPending}>
          {t('common.save')}
        </Button>
      </div>
    </form>
  );
}
