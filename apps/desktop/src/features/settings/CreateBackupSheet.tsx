import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { useHost } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { useDaemonMutation } from '@/ipc/mutations';
import type { ApiError } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { baseName } from '@/lib/paths';
import { Button } from '@/ui/Button';
import { InlineError } from '@/ui/InlineError';
import { SecureField } from '@/ui/SecureField';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { showToast } from '@/ui/Toast';
import styles from './BackupSheets.module.css';

/** `BackupPassword::MIN_CHARS` and `MAX_BYTES` in cm-model. */
const MIN_PASSWORD_CHARACTERS = 12;
const MAX_PASSWORD_BYTES = 1024;

function passwordProblem(password: string): 'tooShort' | 'tooLong' | null {
  if ([...password].length < MIN_PASSWORD_CHARACTERS) return 'tooShort';
  if (new TextEncoder().encode(password).length > MAX_PASSWORD_BYTES) return 'tooLong';
  return null;
}

/** Choose a backup password twice, then where to save the encrypted file. */
export function CreateBackupSheet(props: ModalProps) {
  const { t } = useTranslation();
  const host = useHost();
  const [password, setPassword] = useState('');
  const [again, setAgain] = useState('');
  const [submitted, setSubmitted] = useState(false);
  const [error, setError] = useState<ApiError | null>(null);
  /** A file that already exists, waiting for the person to agree to replace it. */
  const [existing, setExisting] = useState<string | null>(null);
  const create = useDaemonMutation('backup.create', {
    onSuccess: ({ path }) => {
      props.onOpenChange(false);
      showToast({ title: t('settings.backup.saved', { file: baseName(path) }), tone: 'success' });
    },
    onError: (failure, { path }) => {
      const problem = toApiError(failure);
      if (problem.code === 'backup_file_exists') setExisting(path);
      else setError(problem);
    },
  });

  const problem = passwordProblem(password);
  const mismatch = again.length > 0 && again !== password;

  const save = async () => {
    setSubmitted(true);
    setError(null);
    setExisting(null);
    if (problem || again !== password) return;
    const date = new Date().toISOString().slice(0, 10);
    try {
      const destination = await host.chooseBackupDestination(`Claude Manager ${date}.cmbackup`);
      if (destination) {
        // The save panel already asked before choosing an existing file.
        create.mutate({ path: destination.path, password, overwrite: destination.replaces });
      }
    } catch (failure) {
      setError(toApiError(failure));
    }
  };

  return (
    <Sheet
      {...props}
      size="small"
      title={t('settings.backup.createTitle')}
      description={t('settings.backup.createDescription')}
      isDismissable={password.length === 0}
      footer={(close) => (
        <>
          <Button onPress={close}>{t('common.cancel')}</Button>
          <Button variant="primary" isPending={create.isPending} onPress={() => void save()}>
            {t('settings.backup.save')}
          </Button>
        </>
      )}
    >
      <form
        className={styles.form}
        onSubmit={(event) => {
          event.preventDefault();
          void save();
        }}
      >
        <SecureField
          label={t('settings.backup.password')}
          value={password}
          onChange={setPassword}
          autoFocus
          description={t('settings.backup.passwordHint', { min: MIN_PASSWORD_CHARACTERS })}
          errorMessage={
            submitted && problem
              ? t(
                  problem === 'tooShort'
                    ? 'settings.backup.passwordTooShort'
                    : 'settings.backup.passwordTooLong',
                  { min: MIN_PASSWORD_CHARACTERS },
                )
              : undefined
          }
        />
        <SecureField
          label={t('settings.backup.confirmPassword')}
          value={again}
          onChange={setAgain}
          errorMessage={
            (submitted || mismatch) && again !== password
              ? t('settings.backup.passwordMismatch')
              : undefined
          }
        />
        <Collapse isOpen={existing !== null} gap="16px">
          {existing && (
            <InlineError
              tone="warn"
              title={t('settings.backup.replaceTitle', { file: baseName(existing) })}
              hint={t('settings.backup.replaceHint')}
              actions={
                <Button
                  size="small"
                  variant="primary"
                  isPending={create.isPending}
                  onPress={() => create.mutate({ path: existing, password, overwrite: true })}
                >
                  {t('settings.backup.replace')}
                </Button>
              }
            />
          )}
        </Collapse>
        <Collapse isOpen={error !== null} gap="16px">
          {error && <ErrorNotice error={error} />}
        </Collapse>
        <button type="submit" hidden />
      </form>
    </Sheet>
  );
}
