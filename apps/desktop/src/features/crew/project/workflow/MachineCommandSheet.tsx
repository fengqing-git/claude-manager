import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { toApiError } from '@/ipc/errors';
import type { ApiError, CrewProject } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { showToast } from '@/ui/Toast';
import { useShownProject } from '../../lineup/edits/overlays';
import { useCrewEdits } from '../../lineup/edits/useCrewEdits';
import { CommandField, isTooLong, RunsAsYou } from './CommandField';
import { useWritableFolders } from './useWritableFolders';
import styles from './Workflow.module.css';

/** The shape the command prints, with sample names. */
const OUTPUT = `{"machines":[{"name":"linux-box","slots":2,
  "running":[{"label":"integration tests","task":"t00003",
              "since":"2026-12-05T09:30:00Z"}],
  "queued":[{"label":"release build"}]}]}`;

/** What a machine may add of its disks, in bytes. */
const DISKS = `"disks":[{"name":"C:","freeBytes":81000000000,
          "totalBytes":476000000000}]`;

/** How the project's build and test machines are asked who runs and who waits. */
export function MachineCommandSheet({
  project: given,
  ...props
}: ModalProps & { project: CrewProject }) {
  const { t } = useTranslation();
  const project = useShownProject(given);
  const edits = useCrewEdits(project.id);
  const folders = useWritableFolders(project);
  const [saved] = useState(project.machineCommand || undefined);
  const [command, setCommand] = useState(saved ?? '');
  const [refusal, setRefusal] = useState<ApiError | null>(null);
  const [saving, setSaving] = useState<'save' | 'off' | null>(null);
  const isChanged = command.trim() !== (saved ?? '');

  const keep = async (machineCommand: string, as: 'save' | 'off') => {
    setSaving(as);
    setRefusal(null);
    const kept = await edits.update({ machineCommand }, (error) => setRefusal(toApiError(error)));
    setSaving(null);
    if (!kept) return;
    showToast({
      title: t(
        as === 'off' ? 'crewPanels.machineCommand.removed' : 'crewPanels.machineCommand.saved',
      ),
      tone: 'success',
    });
    props.onOpenChange(false);
  };

  return (
    <Sheet
      {...props}
      size="medium"
      isDismissable={!isChanged}
      title={t('crewPanels.machineCommand.title')}
      description={t('crewPanels.machineCommand.about')}
      footer={(close) => (
        <>
          {saved && (
            <Button
              variant="plain"
              tone="danger"
              isPending={saving === 'off'}
              onPress={() => void keep('', 'off')}
              className={styles.footStart}
            >
              {t('crewPanels.machineCommand.remove')}
            </Button>
          )}
          <Button onPress={close}>{t('common.cancel')}</Button>
          <Button
            variant="primary"
            isPending={saving === 'save'}
            isDisabled={!command.trim() || !isChanged || isTooLong(command)}
            onPress={() => void keep(command.trim(), 'save')}
          >
            {t('crewPanels.common.save')}
          </Button>
        </>
      )}
    >
      <div className={styles.form}>
        <RunsAsYou>{t('crewPanels.machineCommand.warning')}</RunsAsYou>
        <CommandField
          label={t('crewPanels.machineCommand.command')}
          placeholder="/usr/local/bin/machines --json"
          value={command}
          onChange={(value) => {
            setRefusal(null);
            setCommand(value);
          }}
          folders={folders}
        />
        <div className={styles.contract}>
          <p>{t('crewPanels.machineCommand.format')}</p>
          <pre>{OUTPUT}</pre>
          <p>{t('crewPanels.machineCommand.disksFormat')}</p>
          <pre>{DISKS}</pre>
        </div>
        {refusal && <ErrorNotice error={refusal} title={t('crewPanels.common.notSaved')} />}
      </div>
    </Sheet>
  );
}
