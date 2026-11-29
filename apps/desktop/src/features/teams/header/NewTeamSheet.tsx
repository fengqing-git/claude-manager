import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import type { Team } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { Sheet } from '@/ui/Sheet';
import { TextField } from '@/ui/TextField';
import { useCreateTeam } from '../useTeamsMutations';
import styles from './NewTeamSheet.module.css';

const MAX_NAME = 64;

/** Names a new team; it starts with the twelve preset roles, its members set in its settings. */
export function NewTeamSheet({
  isOpen,
  onOpenChange,
  onCreated,
}: {
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
  onCreated: (team: Team) => void;
}) {
  const { t } = useTranslation();
  const [name, setName] = useState('');
  const create = useCreateTeam();
  const showError = useErrorToast();
  const trimmed = name.trim();
  const save = (close: () => void) => {
    if (trimmed === '' || create.isPending) return;
    create.mutate(
      { name: trimmed, withPresets: true },
      {
        onSuccess: (team) => {
          setName('');
          close();
          onCreated(team);
        },
        onError: (error) => showError(error),
      },
    );
  };
  return (
    <Sheet
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      title={t('teams.newTeam.title')}
      description={t('teams.newTeam.description')}
      size="small"
      isDismissable={trimmed === ''}
      footer={(close) => (
        <>
          <Button onPress={close}>{t('common.cancel')}</Button>
          <Button
            variant="primary"
            isDisabled={trimmed === ''}
            isPending={create.isPending}
            onPress={() => save(close)}
          >
            {t('teams.newTeam.create')}
          </Button>
        </>
      )}
    >
      {(close) => (
        <form
          className={styles.form}
          onSubmit={(event) => {
            event.preventDefault();
            save(close);
          }}
        >
          <TextField
            label={t('teams.newTeam.name')}
            placeholder={t('teams.newTeam.placeholder')}
            value={name}
            onChange={setName}
            maxLength={MAX_NAME}
            autoFocus
          />
        </form>
      )}
    </Sheet>
  );
}
