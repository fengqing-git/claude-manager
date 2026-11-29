import { Plus, Star, X } from 'lucide-react';
import { useState } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { useFolderPick } from '@/features/workspace/useFolderPick';
import { useHost } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { useInstances } from '@/ipc/queries';
import type { ApiError, InstanceView, Team } from '@/ipc/types';
import { useListMotion } from '@/lib/motion/useListMotion';
import { baseName, tildePath } from '@/lib/paths';
import { showToast } from '@/ui/Toast';
import { MAX_TEAM_FOLDERS } from '../settings/limits';
import { checksHolder } from '../settings/projects/checksAdapter';
import { useQueuedTeamChange, useTeamChange } from '../settings/teamMutations';
import { Section } from './Section';
import styles from './TeamFile.module.css';

function AddButton({
  isDisabled,
  isPending,
  onPress,
}: {
  isDisabled: boolean;
  isPending?: boolean;
  onPress: () => void;
}) {
  const { t } = useTranslation();
  return (
    <Button className={styles.smallButton} isDisabled={isDisabled || isPending} onPress={onPress}>
      <Plus aria-hidden="true" />
      {t('teamsSettings.file.folders.add')}
    </Button>
  );
}

/** Chooses a folder and shares it with the team's 監工 account first when it is not yet. */
function AddWithAccount({
  view,
  isDisabled,
  onPicked,
}: {
  view: InstanceView;
  isDisabled: boolean;
  onPicked: (path: string) => void;
}) {
  const pick = useFolderPick(view);
  const [isPicking, setPicking] = useState(false);
  return (
    <AddButton
      isDisabled={isDisabled}
      isPending={isPicking}
      onPress={async () => {
        setPicking(true);
        try {
          const path = await pick();
          if (path) onPicked(path);
        } finally {
          setPicking(false);
        }
      }}
    />
  );
}

function AddPlain({
  isDisabled,
  onPicked,
}: {
  isDisabled: boolean;
  onPicked: (path: string) => void;
}) {
  const host = useHost();
  return (
    <AddButton
      isDisabled={isDisabled}
      onPress={async () => {
        const path = await host.pickFolder();
        if (path) onPicked(path);
      }}
    />
  );
}

/**
 * 專案資料夾: where the team works. The first is where its main conversations start; a folder
 * not yet shared is shared with the team's 監工 as it is added.
 */
export function FoldersPart({ team }: { team: Team }) {
  const { t } = useTranslation();
  const { data: instances } = useInstances();
  const [refusal, setRefusal] = useState<ApiError | null>(null);
  const update = useTeamChange('teams.update', {
    onError: (error) => setRefusal(toApiError(error)),
    onSuccess: () => setRefusal(null),
  });
  const queue = useQueuedTeamChange();
  const holder = checksHolder(team);
  const view = instances?.find((candidate) => candidate.instance.id === holder);
  const folders = team.folders;
  const rows = useListMotion(folders, (folder) => folder);
  const isFull = folders.length >= MAX_TEAM_FOLDERS;
  const save = (next: string[]) => update.mutate({ team: team.id, folders: next });
  const add = (path: string) => {
    if (!folders.includes(path)) save([...folders, path]);
  };
  // A folder taken out can be put back for a moment, where it was: only the list changes, its
  // check and the work in it stay as they were.
  const remove = (folder: string, name: string) => {
    const at = folders.indexOf(folder);
    update.mutate(
      { team: team.id, folders: folders.filter((other) => other !== folder) },
      {
        onSuccess: () =>
          showToast({
            title: t('teamsSettings.file.folders.removed', { name }),
            action: {
              label: t('teamsSettings.file.undo'),
              onAction: () =>
                void queue('teams.update', team.id, (latest) =>
                  latest.folders.includes(folder) || latest.folders.length >= MAX_TEAM_FOLDERS
                    ? null
                    : {
                        team: latest.id,
                        folders: latest.folders.toSpliced(
                          Math.min(at, latest.folders.length),
                          0,
                          folder,
                        ),
                      },
                ),
            },
          }),
      },
    );
  };
  return (
    <Section
      id="folders"
      title={t('teamsSettings.file.sections.folders')}
      aside={
        view ? (
          <AddWithAccount view={view} isDisabled={isFull} onPicked={add} />
        ) : (
          <AddPlain isDisabled={isFull} onPicked={add} />
        )
      }
    >
      <div className={styles.rows}>
        {folders.length === 0 && (
          <p className={styles.sentence} data-fixed="">
            {t('teamsSettings.projects.noFolders')}
          </p>
        )}
        <div className={styles.rowList} {...rows.listProps}>
          {rows.entries.map((entry) => {
            const folder = entry.key;
            const name = baseName(folder);
            const index = folders.indexOf(folder);
            return (
              <div key={folder} className={styles.rowItem} {...rows.rowProps(entry)}>
                <div className={styles.row}>
                  <svg className={styles.rowIcon} viewBox="0 0 24 24" aria-hidden="true">
                    <path d="M3.5 7.5a2 2 0 0 1 2-2h4l2 2h7a2 2 0 0 1 2 2v7.5a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z" />
                  </svg>
                  <div className={styles.rowText}>
                    <span className={styles.rowName}>
                      {name}
                      {index === 0 && (
                        <span className={styles.badge}>{t('teamsSettings.projects.main')}</span>
                      )}
                    </span>
                    <span className={styles.rowPath} title={tildePath(folder)}>
                      {tildePath(folder)}
                    </span>
                  </div>
                  {index > 0 && (
                    <Button
                      className={styles.iconButton}
                      aria-label={t('teamsSettings.projects.makeMain', { name })}
                      onPress={() => save([folder, ...folders.filter((other) => other !== folder)])}
                    >
                      <Star aria-hidden="true" />
                    </Button>
                  )}
                  <Button
                    className={styles.iconButton}
                    aria-label={t('teamsSettings.projects.removeFolder', { name })}
                    isDisabled={update.isPending}
                    onPress={() => remove(folder, name)}
                  >
                    <X aria-hidden="true" />
                  </Button>
                </div>
              </div>
            );
          })}
        </div>
        <p className={styles.footnote}>
          {isFull
            ? t('teamsSettings.projects.foldersFull', { max: MAX_TEAM_FOLDERS })
            : t('teamsSettings.file.folders.hint')}
        </p>
        {refusal && (
          <div role="alert" className={styles.notice}>
            <ErrorNotice error={refusal} title={t('teamsSettings.projects.foldersRefused')} />
          </div>
        )}
      </div>
    </Section>
  );
}
