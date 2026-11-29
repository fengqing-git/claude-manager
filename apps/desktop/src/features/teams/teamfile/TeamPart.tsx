import { useQueryClient } from '@tanstack/react-query';
import { useNavigate } from '@tanstack/react-router';
import { Trash2 } from 'lucide-react';
import { useState } from 'react';
import { Button, Input, Label, TextField } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { useInstances } from '@/ipc/queries';
import { applyTeamsEvent } from '@/ipc/teamsEvents';
import type { ApiError, Team } from '@/ipc/types';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button as AppButton } from '@/ui/Button';
import { showToast } from '@/ui/Toast';
import { charLength, MAX_TEAM_NAME_CHARS } from '../settings/limits';
import { teamName } from '../settings/projects/teamName';
import { useTeamChange } from '../settings/teamMutations';
import { usePendingEdit } from './pendingEdits';
import { Section } from './Section';
import styles from './TeamFile.module.css';

/** The team's name, kept when the person says so; Escape puts back the one it has. */
function Rename({ team }: { team: Team }) {
  const { t } = useTranslation();
  const { data: instances } = useInstances();
  const current = teamName(team, instances, t);
  const [draft, setDraft] = useState<string | null>(null);
  const showError = useErrorToast();
  const rename = useTeamChange('teams.update', {
    onSuccess: () => setDraft(null),
    onError: (error) => showError(error),
  });
  const value = draft ?? current;
  const trimmed = value.trim();
  const problem =
    draft === null
      ? undefined
      : trimmed === ''
        ? t('teamsSettings.projects.nameRequired')
        : charLength(trimmed) > MAX_TEAM_NAME_CHARS
          ? t('teamsSettings.projects.nameTooLong', { max: MAX_TEAM_NAME_CHARS })
          : undefined;
  const isChanged = draft !== null && trimmed !== current;
  // Closing the sheet keeps a new name being typed; one that cannot be a name is asked about.
  usePendingEdit(isChanged, async () => {
    if (problem) return 'invalid';
    try {
      await rename.mutateAsync({ team: team.id, name: trimmed });
      return 'saved';
    } catch {
      return 'failed';
    }
  });
  return (
    <form
      className={styles.row}
      onSubmit={(event) => {
        event.preventDefault();
        if (isChanged && !problem) rename.mutate({ team: team.id, name: trimmed });
      }}
    >
      <div className={styles.rowText}>
        <TextField
          value={value}
          onChange={setDraft}
          isInvalid={problem !== undefined}
          className={styles.nameField}
          onKeyDown={(event) => {
            if (event.key === 'Escape' && draft !== null) {
              event.preventDefault();
              setDraft(null);
            } else event.continuePropagation();
          }}
        >
          <Label className={styles.rowLabel}>{t('teamsSettings.projects.name')}</Label>
          <Input className={styles.nameInput} />
        </TextField>
        {problem ? (
          <span className={styles.inlineError} role="alert">
            {problem}
          </span>
        ) : (
          !team.name && (
            <span className={styles.rowPath}>{t('teamsSettings.projects.nameFromAccount')}</span>
          )
        )}
      </div>
      <Button
        type="submit"
        className={styles.smallButton}
        isDisabled={!isChanged || problem !== undefined || rename.isPending}
      >
        {t('teamsSettings.projects.rename')}
      </Button>
    </form>
  );
}

/**
 * 刪除團隊, asked first. Its roles, members and memory go; worktrees, branches and conversations
 * stay. A team with work running is refused at first; it is cancelled only when told to.
 */
function Delete({ team }: { team: Team }) {
  const { t } = useTranslation();
  const daemon = useDaemon();
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const { data: instances } = useInstances();
  const [isAsking, setAsking] = useState(false);
  const [isDeleting, setDeleting] = useState(false);
  const [refusal, setRefusal] = useState<ApiError | null>(null);
  /** The daemon said work is running: deleting now cancels it. */
  const [isBusy, setBusy] = useState(false);
  const name = teamName(team, instances, t);
  const remove = async () => {
    setDeleting(true);
    setRefusal(null);
    try {
      await daemon.call('teams.delete', { team: team.id, cancel: isBusy });
      // Gone from the list at once, with what was read about it, ahead of `teams.removed`.
      applyTeamsEvent(queryClient, { event: 'teams.removed', data: { id: team.id } });
      setAsking(false);
      showToast({ title: t('teamsSettings.projects.deleted', { name }), tone: 'success' });
      void navigate({ href: '/team' });
    } catch (error) {
      const failure = toApiError(error);
      if (failure.code === 'busy' && !isBusy) setBusy(true);
      else setRefusal(failure);
    } finally {
      setDeleting(false);
    }
  };
  return (
    <div className={styles.row}>
      <div className={styles.rowText}>
        <span className={styles.rowName}>{t('teamsSettings.projects.delete')}</span>
        <span className={styles.rowPath}>{t('teamsSettings.projects.deleteHint')}</span>
      </div>
      <Button className={styles.dangerButton} onPress={() => setAsking(true)}>
        <Trash2 aria-hidden="true" />
        {t('teamsSettings.projects.deleteButton')}
      </Button>
      <AlertDialog
        isOpen={isAsking}
        onOpenChange={(open) => {
          setAsking(open);
          if (!open) {
            setRefusal(null);
            setBusy(false);
          }
        }}
        tone="danger"
        icon={<Trash2 />}
        title={t(
          isBusy ? 'teamsSettings.projects.deleteBusyTitle' : 'teamsSettings.projects.deleteAsk',
          { name },
        )}
        isDismissable={!isDeleting}
        actions={(close) => (
          <>
            <AppButton onPress={close} isDisabled={isDeleting}>
              {t('common.cancel')}
            </AppButton>
            <AppButton variant="destructive" isPending={isDeleting} onPress={() => void remove()}>
              {isBusy
                ? t('teamsSettings.projects.cancelAndDelete')
                : t('teamsSettings.projects.deleteConfirm')}
            </AppButton>
          </>
        )}
      >
        <p>
          {t(
            isBusy ? 'teamsSettings.projects.deleteBusyBody' : 'teamsSettings.projects.deleteBody',
          )}
        </p>
        {refusal && (
          <ErrorNotice error={refusal} title={t('teamsSettings.projects.deleteRefused')} />
        )}
      </AlertDialog>
    </div>
  );
}

/** 團隊: renaming it, and deleting it behind a confirmation. */
export function TeamPart({ team }: { team: Team }) {
  const { t } = useTranslation();
  return (
    <Section id="team" title={t('teamsSettings.file.sections.team')}>
      <div className={styles.rows}>
        <Rename team={team} />
        <Delete team={team} />
      </div>
    </Section>
  );
}
