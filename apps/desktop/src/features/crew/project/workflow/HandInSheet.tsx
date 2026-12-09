import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { toApiError } from '@/ipc/errors';
import type { ApiError, CrewHandInCommands, CrewProject } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { Disclosure } from '@/ui/Disclosure';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { showToast } from '@/ui/Toast';
import { useShownProject } from '../../lineup/edits/overlays';
import { useCrewEdits } from '../../lineup/edits/useCrewEdits';
import { CommandField, isTooLong, RunsAsYou } from './CommandField';
import { useWritableFolders } from './useWritableFolders';
import styles from './Workflow.module.css';

/** What the daemon hands each command, in its environment. */
const ENVIRONMENT = [
  'CM_TASK_ID',
  'CM_TASK_TITLE',
  'CM_TASK_REF',
  'CM_BRANCH',
  'CM_COMMIT',
  'CM_BASE',
  'CM_GOAL_BRANCH',
  'CM_WORKTREE',
  'CM_PROJECT_DIR',
  'CM_HAND_IN_ID',
] as const;

const HAND_IN_OUTPUT = '{"id":"MR-128"}';
const STATUS_OUTPUT =
  '{"state":"queued | verifying | merged | rejected",\n "position":2, "reason":"…", ' +
  '"commit":"sha",\n "branch":"green | red"}';

function Contract() {
  const { t } = useTranslation();
  return (
    <div className={styles.contract}>
      <dl className={styles.environment}>
        {ENVIRONMENT.map((name) => (
          <div key={name}>
            <dt>{name}</dt>
            <dd>{t(`crewPanels.handIn.env.${name}`)}</dd>
          </div>
        ))}
      </dl>
      <p>{t('crewPanels.handIn.handInPrints')}</p>
      <pre>{HAND_IN_OUTPUT}</pre>
      <p>{t('crewPanels.handIn.statusPrints')}</p>
      <pre>{STATUS_OUTPUT}</pre>
      <p>{t('crewPanels.handIn.statusBranch')}</p>
    </div>
  );
}

/** The project's own merge queue: what `merge` runs, and how its state is asked. */
export function HandInSheet({ project: given, ...props }: ModalProps & { project: CrewProject }) {
  const { t } = useTranslation();
  const project = useShownProject(given);
  const edits = useCrewEdits(project.id);
  const folders = useWritableFolders(project);
  const [saved] = useState(project.handIn?.command ? project.handIn : undefined);
  const [command, setCommand] = useState(saved?.command ?? '');
  const [status, setStatus] = useState(saved?.status ?? '');
  const [refusal, setRefusal] = useState<ApiError | null>(null);
  const [saving, setSaving] = useState<'save' | 'off' | null>(null);
  const isChanged =
    command.trim() !== (saved?.command ?? '') || status.trim() !== (saved?.status ?? '');

  const keep = async (next: CrewHandInCommands, as: 'save' | 'off') => {
    setSaving(as);
    setRefusal(null);
    const kept = await edits.update({ handIn: next }, (error) => setRefusal(toApiError(error)));
    setSaving(null);
    if (!kept) return;
    showToast({
      title: t(as === 'off' ? 'crewPanels.handIn.turnedOff' : 'crewPanels.handIn.saved'),
      tone: 'success',
    });
    props.onOpenChange(false);
  };
  const edit = (set: (value: string) => void) => (value: string) => {
    setRefusal(null);
    set(value);
  };

  return (
    <Sheet
      {...props}
      size="medium"
      isDismissable={!isChanged}
      title={t('crewPanels.handIn.title')}
      description={t('crewPanels.handIn.about')}
      footer={(close) => (
        <>
          {saved && (
            <Button
              variant="plain"
              tone="danger"
              isPending={saving === 'off'}
              onPress={() => void keep({ command: '' }, 'off')}
              className={styles.footStart}
            >
              {t('crewPanels.handIn.turnOff')}
            </Button>
          )}
          <Button onPress={close}>{t('common.cancel')}</Button>
          <Button
            variant="primary"
            isPending={saving === 'save'}
            isDisabled={!command.trim() || !isChanged || isTooLong(command) || isTooLong(status)}
            onPress={() => {
              const next = status.trim() ? { status: status.trim() } : {};
              void keep({ command: command.trim(), ...next }, 'save');
            }}
          >
            {t('crewPanels.common.save')}
          </Button>
        </>
      )}
    >
      <div className={styles.form}>
        <RunsAsYou>{t('crewPanels.handIn.warning')}</RunsAsYou>
        <CommandField
          label={t('crewPanels.handIn.command')}
          description={t('crewPanels.handIn.commandHint')}
          placeholder="/usr/local/bin/hand-in"
          value={command}
          onChange={edit(setCommand)}
          folders={folders}
        />
        <CommandField
          label={t('crewPanels.handIn.status')}
          description={t('crewPanels.handIn.statusHint')}
          value={status}
          onChange={edit(setStatus)}
          folders={folders}
        />
        <Disclosure title={t('crewPanels.handIn.contract')}>
          <Contract />
        </Disclosure>
        {refusal && <ErrorNotice error={refusal} title={t('crewPanels.common.notSaved')} />}
      </div>
    </Sheet>
  );
}
