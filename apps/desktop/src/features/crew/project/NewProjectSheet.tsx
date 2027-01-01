import { useQueryClient } from '@tanstack/react-query';
import { Folder, FolderPlus } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { Button as AriaButton, Radio, RadioGroup } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { saidProvider } from '@/features/claudeChat/provider';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useDaemon, useHost } from '@/ipc/DaemonProvider';
import type { CrewProject, CrewWorker } from '@/ipc/types';
import { baseName, tildePath } from '@/lib/paths';
import { useNow } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { faceDot } from '../lineup/editor/WhoPanel';
import { writeProject } from '../lineup/edits/projectEdits';
import { untoldWords, workerWords } from '../model/words';
import { accountOf, isAccount, providerOfWorker, workerKey } from '../model/workers';
import { AntigravityNote } from '../people/AntigravityNote';
import { FacesTogether, WorkerFace } from '../people/WorkerFace';
import { WorkerName } from '../people/WorkerName';
import { useFreshWorkers } from '../useFreshWorkers';
import { useWhen } from '../useWhen';
import { useWorkers } from '../useWorkers';
import styles from './NewProjectSheet.module.css';
import { useShareFolder } from './useShareFolder';

const isFree = (worker: CrewWorker) => worker.state === 'ready' || worker.state === 'working';

/** A new project: the folder it works in, and the account that leads it. */
export function NewProjectSheet({
  onCreated,
  ...props
}: ModalProps & { onCreated: (project: CrewProject) => void }) {
  const { t } = useTranslation();
  const { clock } = useWhen();
  const now = useNow(30_000, props.isOpen);
  const daemon = useDaemon();
  const host = useHost();
  const queryClient = useQueryClient();
  const showError = useErrorToast();
  const share = useShareFolder();
  const { workers } = useWorkers();
  useFreshWorkers(workers, props.isOpen);
  const [folder, setFolder] = useState<string | null>(null);
  const [picked, setPicked] = useState<string | null>(null);
  const [isCreating, setCreating] = useState(false);
  const list = useRef<HTMLDivElement>(null);
  // What is said of the one just picked takes room from the list, which may be low already.
  useEffect(() => {
    if (picked === null) return;
    list.current?.querySelector('[data-selected]')?.scrollIntoView({ block: 'nearest' });
  }, [picked]);
  const accounts = (workers ?? []).filter((worker) => isAccount(worker.worker));
  const fallback = accounts.find(isFree) ?? accounts[0];
  const lead = accounts.find((worker) => workerKey(worker.worker) === picked) ?? fallback ?? null;
  const leads = lead ? [lead.worker] : [];
  const choose = async () => {
    const path = await host.pickFolder();
    if (path) setFolder(path);
  };
  const create = async (close: () => void) => {
    if (!folder) return;
    setCreating(true);
    try {
      const account = lead ? accountOf(lead.worker) : undefined;
      const { provider } = saidProvider(lead && providerOfWorker(lead.worker));
      if (account && !(await share(folder, account))) return;
      const project = await daemon.call('crew.createProject', {
        folders: [folder],
        ...(account ? { lead: account } : {}),
        ...(provider ? { leadProvider: provider } : {}),
      });
      writeProject(queryClient, project);
      setFolder(null);
      setPicked(null);
      close();
      onCreated(project);
    } catch (error) {
      showError(error);
    } finally {
      setCreating(false);
    }
  };
  return (
    <Sheet
      {...props}
      size="small"
      title={t('crewLineup.newProject.title')}
      isDismissable={folder === null}
      footer={(close) => (
        <div className={styles.foot}>
          {/* By the buttons, where no window is too low to show it before the press. */}
          <div className={styles.note} role="status">
            <AntigravityNote offered={leads} chosen={leads} />
          </div>
          <div className={styles.buttons}>
            <Button onPress={close}>{t('common.cancel')}</Button>
            <Button
              variant="primary"
              isDisabled={!folder}
              isPending={isCreating}
              onPress={() => void create(close)}
            >
              {t('crewLineup.newProject.create')}
            </Button>
          </div>
        </div>
      )}
    >
      <div className={styles.form}>
        <AriaButton
          className={styles.folder}
          data-chosen={folder ? '' : undefined}
          aria-label={
            folder
              ? t('crewLineup.newProject.otherFolder', { name: baseName(folder) })
              : t('crewLineup.newProject.folder')
          }
          onPress={() => void choose()}
        >
          <span className={styles.folderMark} aria-hidden="true">
            {folder ? <Folder /> : <FolderPlus />}
          </span>
          <span className={styles.folderText}>
            <span className={styles.folderName}>
              {folder ? baseName(folder) : t('crewLineup.newProject.folder')}
            </span>
            {folder && <span className={styles.folderPath}>{tildePath(folder)}</span>}
          </span>
        </AriaButton>
        {accounts.length > 0 && (
          <RadioGroup
            aria-label={t('crewLineup.newProject.lead')}
            value={lead ? workerKey(lead.worker) : null}
            onChange={setPicked}
            className={styles.leads}
          >
            <span className={styles.label}>{t('crewLineup.newProject.lead')}</span>
            <div ref={list} className={styles.list}>
              {accounts.map((worker) => {
                const words = workerWords(t, worker, now, clock);
                const untold = untoldWords(t, worker.worker, accounts);
                return (
                  <Radio
                    key={workerKey(worker.worker)}
                    value={workerKey(worker.worker)}
                    className={styles.lead}
                  >
                    <FacesTogether workers={accounts}>
                      <WorkerFace
                        worker={worker.worker}
                        name={worker.name}
                        size={24}
                        dot={faceDot(worker)}
                      />
                    </FacesTogether>
                    <WorkerName
                      worker={worker.worker}
                      name={worker.name}
                      className={styles.leadName}
                    />
                    {untold && <span className="visually-hidden">{untold}</span>}
                    <span className={styles.leadState} data-tone={words.tone}>
                      {words.text}
                    </span>
                    <span className={styles.radio} aria-hidden="true" />
                  </Radio>
                );
              })}
            </div>
          </RadioGroup>
        )}
      </div>
    </Sheet>
  );
}
