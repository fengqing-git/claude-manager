import { FolderLock } from 'lucide-react';
import { useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import type { TerminalTab } from '@/features/terminal/terminalStore';
import type { InstanceId } from '@/ipc/types';
import { baseName } from '@/lib/paths';
import { Button } from '@/ui/Button';
import { EmptyState } from '@/ui/EmptyState';
import { agentBefore, changeAgent, settleAgentChange } from '../engine/agentChange';
import { folderName } from '../permission/folderName';
import { providerName } from '../provider';
import styles from './FolderQuestion.module.css';
import { allowFolder } from './folderConsent';

export interface FolderQuestionProps {
  tab: Pick<TerminalTab, 'id' | 'provider' | 'cwd' | 'error'>;
  /** The yes is on its way. */
  isStarting: boolean;
  /** Starts the conversation again, which now says that its agent may work here. */
  onStart: () => void;
  onClose: () => void;
  instance: InstanceId;
}

/**
 * In place of a conversation in a folder its agent was never used in: what the agent would run
 * there, and whether it may. Asked once for each folder of the account.
 */
export function FolderQuestion({
  tab,
  isStarting,
  onStart,
  onClose,
  instance,
}: FolderQuestionProps) {
  const { t } = useTranslation();
  const root = useRef<HTMLDivElement>(null);
  // On the question, never on its yes: a key pressed for what was here before must not say it.
  useEffect(() => {
    if (document.activeElement === document.body) root.current?.focus({ preventScroll: true });
  }, []);
  const name = providerName(tab.provider);
  // Whom the person changed it from: what is written already can go back there.
  const before = agentBefore(tab.id);
  useEffect(() => settleAgentChange(tab.id, instance, false), [tab.id, instance]);
  const folder = tab.error?.params?.folder ?? tab.cwd;
  const allow = () => {
    allowFolder(tab.id);
    settleAgentChange(tab.id, instance, true);
    onStart();
  };
  return (
    <div ref={root} tabIndex={-1} className={styles.state}>
      <EmptyState
        icon={<FolderLock />}
        title={
          <span role="status">
            {t('agy.chat.folder.title', { name, folder: baseName(folder) })}
          </span>
        }
        description={
          <>
            {t('agy.chat.folder.body', { name })}
            <span className={styles.path}>{folderName(folder)}</span>
          </>
        }
        actions={
          <>
            <Button variant="primary" isPending={isStarting} onPress={allow}>
              {t('agy.chat.folder.allow')}
            </Button>
            {before && (
              <Button isDisabled={isStarting} onPress={() => changeAgent(tab.id, instance, before)}>
                {t('agy.chat.folder.goBack', { name: providerName(before) })}
              </Button>
            )}
            <Button variant="plain" onPress={onClose}>
              {t('terminal.closeTab')}
            </Button>
          </>
        }
        footnote={t('agy.chat.folder.once')}
      />
    </div>
  );
}
