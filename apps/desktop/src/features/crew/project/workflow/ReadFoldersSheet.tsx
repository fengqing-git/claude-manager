import { Folder, FolderOpen, Plus, TriangleAlert, X } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { isComposing } from '@/features/claudeChat/kit/isComposing';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { useHost } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import type { ApiError, CrewProject } from '@/ipc/types';
import { useListMotion } from '@/lib/motion/useListMotion';
import { tildePath } from '@/lib/paths';
import { Button } from '@/ui/Button';
import { IconButton } from '@/ui/IconButton';
import { announce } from '@/ui/LiveRegion';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { TextField } from '@/ui/TextField';
import { useShownProject } from '../../lineup/edits/overlays';
import { useCrewEdits } from '../../lineup/edits/useCrewEdits';
import { MAX_READ_FOLDER_CHARS, MAX_READ_FOLDERS } from '../../lineup/model/limits';
import {
  exampleFolder,
  type FolderProblem,
  folderProblem,
  isSameFolder,
  refusedFolder,
} from './readFolders';
import styles from './Workflow.module.css';

/** Folders members may read without asking, and never change; the person's alone to set. */
export function ReadFoldersSheet({
  project: given,
  ...props
}: ModalProps & { project: CrewProject }) {
  const { t } = useTranslation();
  const host = useHost();
  const project = useShownProject(given);
  const edits = useCrewEdits(project.id);
  const folders = project.memberReadFolders ?? [];
  const rows = useListMotion(folders, (folder) => folder);
  const [draft, setDraft] = useState('');
  const [refusal, setRefusal] = useState<ApiError | null>(null);
  const [keptAs, setKeptAs] = useState<string | null>(null);
  // Listed already, as it turned out once its links were followed.
  const [isRepeat, setIsRepeat] = useState(false);
  const [isPicking, setIsPicking] = useState(false);
  const typed = draft.trim();
  const refused = refusal ? refusedFolder(refusal) : null;
  // Refused for a folder already listed, its row says why; else it is what was just typed.
  const listed =
    refused?.folder !== undefined && folders.includes(refused.folder) ? refused.folder : null;
  const problem =
    folderProblem(typed, folders) ??
    (isRepeat ? 'taken' : null) ??
    (refused && listed === null ? refused.problem : null);
  const example = exampleFolder(project.folders[0]);
  const say = (shown: FolderProblem) =>
    t(`crewPanels.readFolders.${shown}`, {
      count: shown === 'full' ? MAX_READ_FOLDERS : MAX_READ_FOLDER_CHARS,
    });

  const keep = (memberReadFolders: string[]) => {
    setRefusal(null);
    setKeptAs(null);
    setIsRepeat(false);
    return edits.update({ memberReadFolders }, (error) => setRefusal(toApiError(error)));
  };
  const add = async (folder: string) => {
    if (!folder) return;
    // What the field can name stays in it, to be changed.
    if (folderProblem(folder, folders)) {
      setDraft(folder);
      return;
    }
    setDraft('');
    const kept = await keep([...folders, folder]);
    // Refused, the words come back to be changed.
    if (!kept) {
      setDraft(folder);
      return;
    }
    const [added] = (kept.memberReadFolders ?? []).filter((each) => !folders.includes(each));
    if (added === undefined) {
      setDraft(folder);
      setIsRepeat(true);
      return;
    }
    // Kept where it really is, once links were followed.
    if (!isSameFolder(added, folder)) {
      setKeptAs(added);
      announce(t('crewPanels.readFolders.keptAs', { folder: tildePath(added) }));
    }
  };
  const pick = async () => {
    setIsPicking(true);
    try {
      const folder = await host.pickFolder();
      if (folder) await add(folder);
    } finally {
      setIsPicking(false);
    }
  };

  return (
    <Sheet
      {...props}
      size="medium"
      title={t('crewPanels.readFolders.title')}
      description={t('crewPanels.readFolders.about')}
      footer={(close) => <Button onPress={close}>{t('crewPanels.common.done')}</Button>}
    >
      <div className={styles.form}>
        <div className={styles.addRow}>
          <TextField
            aria-label={t('crewPanels.readFolders.add')}
            placeholder={
              example
                ? t('crewPanels.readFolders.placeholder', { example })
                : t('crewPanels.readFolders.placeholderBare')
            }
            isMono
            value={draft}
            onChange={(value) => {
              setRefusal(null);
              setKeptAs(null);
              setIsRepeat(false);
              setDraft(value);
            }}
            errorMessage={problem ? say(problem) : undefined}
            description={
              keptAs ? t('crewPanels.readFolders.keptAs', { folder: tildePath(keptAs) }) : undefined
            }
            spellCheck="false"
            autoCorrect="off"
            className={styles.addField}
            trailing={
              <IconButton
                label={t('crewPanels.readFolders.choose')}
                icon={<FolderOpen />}
                size="small"
                isDisabled={folders.length >= MAX_READ_FOLDERS}
                isPending={isPicking}
                onPress={() => void pick()}
              />
            }
            onKeyDown={(event) => {
              // Other keys go on, so Escape still closes the sheet.
              if (event.key !== 'Enter' || isComposing(event)) {
                event.continuePropagation();
                return;
              }
              event.preventDefault();
              void add(typed);
            }}
          />
          <Button
            icon={<Plus />}
            isDisabled={!typed || problem !== null}
            onPress={() => void add(typed)}
          >
            {t('crewPanels.readFolders.addButton')}
          </Button>
        </div>
        {rows.entries.length > 0 ? (
          <ul
            className={styles.list}
            aria-label={t('crewPanels.readFolders.title')}
            {...rows.listProps}
          >
            {rows.entries.map((entry) => {
              const shown = tildePath(entry.item);
              const why = refused && entry.item === listed ? say(refused.problem) : null;
              return (
                <li key={entry.key} className={styles.item} {...rows.rowProps(entry)}>
                  {why ? (
                    <TriangleAlert className={styles.itemWarn} aria-hidden="true" />
                  ) : (
                    <Folder className={styles.itemIcon} aria-hidden="true" />
                  )}
                  <span className={styles.itemText}>
                    <span className={styles.code} title={entry.item}>
                      {shown}
                    </span>
                    {why && <span className={styles.itemProblem}>{why}</span>}
                  </span>
                  <IconButton
                    label={t('crewPanels.readFolders.remove', { folder: shown })}
                    icon={<X />}
                    size="small"
                    onPress={() => void keep(folders.filter((each) => each !== entry.item))}
                  />
                </li>
              );
            })}
          </ul>
        ) : (
          <p className={styles.empty}>{t('crewPanels.readFolders.empty')}</p>
        )}
        {refusal && (listed !== null || refused === null) && (
          <ErrorNotice
            error={refusal}
            title={t('crewPanels.common.notSaved')}
            hint={listed !== null ? t('crewPanels.readFolders.fixListed') : undefined}
          />
        )}
        <p className={styles.fine}>{t('crewPanels.readFolders.advisory')}</p>
      </div>
    </Sheet>
  );
}
