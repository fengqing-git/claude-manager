import { type FormEvent, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { toApiError } from '@/ipc/errors';
import { useAuthMutation } from '@/ipc/mutations';
import type { ApiError } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { TextField } from '@/ui/TextField';
import styles from './ProfileGroup.module.css';
import { usernameProblem } from './profile';

/** The name in place, editable: Return saves, Esc puts it back. */
export function UsernameEditor({ username, onDone }: { username: string; onDone: () => void }) {
  const { t } = useTranslation();
  const [value, setValue] = useState(username);
  const [attempted, setAttempted] = useState(false);
  const [serverError, setServerError] = useState<ApiError | null>(null);
  const update = useAuthMutation('profile.update', {
    onSuccess: onDone,
    onError: (error) => setServerError(toApiError(error)),
  });

  const problem = usernameProblem(value);
  // Too long or a control character shows at once; an empty name only once saving is tried.
  const shownProblem = problem === 'empty' && !attempted ? null : problem;
  const message = serverError
    ? describeError(serverError, currentLanguage()).title
    : shownProblem
      ? t(
          shownProblem === 'empty'
            ? 'accountSection.nameEmpty'
            : shownProblem === 'tooLong'
              ? 'accountSection.nameTooLong'
              : 'accountSection.nameControl',
        )
      : undefined;

  const submit = (event?: FormEvent) => {
    event?.preventDefault();
    setAttempted(true);
    if (problem) return;
    const name = value.trim();
    if (name === username) {
      onDone();
      return;
    }
    update.mutate({ username: name });
  };

  return (
    <form className={styles.editor} onSubmit={submit}>
      <TextField
        className={styles.nameField}
        aria-label={t('accountSection.username')}
        value={value}
        onChange={(next) => {
          setValue(next);
          setServerError(null);
        }}
        onKeyDown={(event) => {
          if (event.key === 'Escape') {
            event.preventDefault();
            onDone();
          }
        }}
        errorMessage={message}
        isInvalid={message !== undefined}
        autoComplete="nickname"
        spellCheck="false"
        autoFocus
      />
      <div className={styles.editorActions}>
        <Button size="small" onPress={onDone}>
          {t('common.cancel')}
        </Button>
        <Button size="small" variant="primary" type="submit" isPending={update.isPending}>
          {t('common.save')}
        </Button>
      </div>
    </form>
  );
}
