import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { toApiError } from '@/ipc/errors';
import { queryKeys } from '@/ipc/queryKeys';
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
const OUTPUT = `{"metrics":[{"key":"merged","label":"Merged today","value":12,"better":"up"},
  {"key":"queue","label":"Merge queue","value":4,"unit":"tasks","better":"down"}],
 "status":"green"}`;

const FIELDS = ['key', 'label', 'value', 'unit', 'better', 'status'] as const;

/** What prints the project's numbers for the dashboard at the top of each goal. */
export function DashboardCommandSheet({
  project: given,
  ...props
}: ModalProps & { project: CrewProject }) {
  const { t } = useTranslation();
  const project = useShownProject(given);
  const edits = useCrewEdits(project.id);
  const folders = useWritableFolders(project);
  const client = useQueryClient();
  const [saved] = useState(project.dashboardCommand || undefined);
  const [command, setCommand] = useState(saved ?? '');
  const [refusal, setRefusal] = useState<ApiError | null>(null);
  const [saving, setSaving] = useState<'save' | 'off' | null>(null);
  const isChanged = command.trim() !== (saved ?? '');

  const keep = async (dashboardCommand: string, as: 'save' | 'off') => {
    setSaving(as);
    setRefusal(null);
    const kept = await edits.update({ dashboardCommand }, (error) => setRefusal(toApiError(error)));
    setSaving(null);
    if (!kept) return;
    void client.invalidateQueries({ queryKey: queryKeys.crewDashboard(project.id) });
    showToast({
      title: t(
        as === 'off' ? 'crewPanels.dashboardCommand.removed' : 'crewPanels.dashboardCommand.saved',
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
      title={t('crewPanels.dashboardCommand.title')}
      description={t('crewPanels.dashboardCommand.about')}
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
              {t('crewPanels.dashboardCommand.remove')}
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
        <RunsAsYou>{t('crewPanels.dashboardCommand.warning')}</RunsAsYou>
        <CommandField
          label={t('crewPanels.dashboardCommand.command')}
          description={t('crewPanels.dashboardCommand.commandHint')}
          placeholder="/usr/local/bin/project-dashboard"
          value={command}
          onChange={(value) => {
            setRefusal(null);
            setCommand(value);
          }}
          folders={folders}
        />
        <div className={styles.contract}>
          <p>{t('crewPanels.dashboardCommand.format')}</p>
          <pre>{OUTPUT}</pre>
          <dl className={styles.environment}>
            {FIELDS.map((name) => (
              <div key={name}>
                <dt>{name}</dt>
                <dd>{t(`crewPanels.dashboardCommand.field.${name}`)}</dd>
              </div>
            ))}
          </dl>
          <p>{t('crewPanels.dashboardCommand.limits')}</p>
        </div>
        {refusal && <ErrorNotice error={refusal} title={t('crewPanels.common.notSaved')} />}
      </div>
    </Sheet>
  );
}
