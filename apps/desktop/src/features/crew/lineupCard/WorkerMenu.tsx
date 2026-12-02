import type { ReactNode } from 'react';
import { MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewWorker } from '@/ipc/types';
import { Menu, MenuItem, MenuSection } from '@/ui/Menu';
import { faceDot } from '../lineup/editor/WhoPanel';
import { placeWord, workerWords } from '../model/words';
import { isAccount, workerKey } from '../model/workers';
import { WorkerFace } from '../people/WorkerFace';
import { useWhen } from '../useWhen';

/** Who could do it: the accounts, then the agents on this computer, each as it is now. */
export function WorkerMenu({
  label,
  workers,
  onlyAccounts,
  now,
  onPick,
  children,
}: {
  label: string;
  workers: readonly CrewWorker[];
  onlyAccounts: boolean;
  now: number;
  onPick: (worker: CrewWorker) => void;
  /** What opens it. */
  children: ReactNode;
}) {
  const { t } = useTranslation();
  const { clock } = useWhen();
  const accounts = workers.filter((worker) => isAccount(worker.worker));
  const agents = onlyAccounts ? [] : workers.filter((worker) => !isAccount(worker.worker));
  const item = (worker: CrewWorker) => {
    const words = workerWords(t, worker, now, clock);
    return (
      <MenuItem
        key={workerKey(worker.worker)}
        id={workerKey(worker.worker)}
        textValue={`${worker.name}, ${words.text}`}
        icon={
          <WorkerFace worker={worker.worker} name={worker.name} size={18} dot={faceDot(worker)} />
        }
        trailing={words.text}
      >
        {worker.name}
      </MenuItem>
    );
  };
  return (
    <MenuTrigger>
      {children}
      <Menu
        aria-label={label}
        placement="bottom start"
        onAction={(key) => {
          const found = workers.find((worker) => workerKey(worker.worker) === key);
          if (found) onPick(found);
        }}
      >
        <MenuSection title={t('crewLineup.editor.accounts')}>{accounts.map(item)}</MenuSection>
        {agents.length > 0 && <MenuSection title={placeWord(t)}>{agents.map(item)}</MenuSection>}
      </Menu>
    </MenuTrigger>
  );
}
