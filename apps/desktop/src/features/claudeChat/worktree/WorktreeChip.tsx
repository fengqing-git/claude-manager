import { GitBranch } from 'lucide-react';
import { useEffect, useLayoutEffect, useState } from 'react';
import { Button, Dialog, DialogTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useChatStore } from '../chatStore';
import { ChatButton } from '../kit/ChatButton';
import { ChatPopover } from '../kit/ChatMenu';
import { ChatTooltip } from '../kit/ChatTooltip';
import { ICON_SM } from '../kit/icons';
import { useWorktreePlaces } from './useWorktreePlaces';
import styles from './WorktreeChip.module.css';
import { refreshSessionWorktree } from './worktreeActions';
import { type SessionWorktree, shortName } from './worktreeModel';
import { useTabWorktrees } from './worktreeStore';

const COPIED_MS = 1600;

/** The worktree's branch, where it started, where it is and what has changed in it. */
function WorktreeFacts({
  tabId,
  worktree,
  isReading,
  onClose,
}: {
  tabId: string;
  worktree: SessionWorktree;
  /** Git is reading the worktree again: what it does not know yet is on its way. */
  isReading: boolean;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const launch = useTerminalStore((state) => state.tabs[tabId]?.worktree);
  const baseRef = useChatStore((state) => state.chats[tabId]?.baseRef ?? null);
  const defaultBranch = useTabWorktrees(tabId).repo?.defaultBranch ?? null;
  const places = useWorktreePlaces(tabId);
  const [isCopied, setIsCopied] = useState(false);

  useEffect(() => {
    if (!isCopied) return;
    const timer = window.setTimeout(() => setIsCopied(false), COPIED_MS);
    return () => window.clearTimeout(timer);
  }, [isCopied]);

  // Only a worktree this tab made started from somewhere the session chose.
  const base =
    launch === undefined || launch.isExisting
      ? null
      : (baseRef ?? launch.base) === 'head'
        ? t('chat.worktree.chip.baseHead')
        : (defaultBranch ?? t('chat.worktree.chip.baseDefault'));
  const unknown = isReading ? t('chat.worktree.chip.reading') : t('chat.worktree.chip.unknown');
  const branch = worktree.isGuessed
    ? unknown
    : (worktree.branch ?? t('chat.worktree.list.noBranch'));
  const changes =
    worktree.changes === null
      ? unknown
      : worktree.changes === 0
        ? t('chat.worktree.chip.noChanges')
        : t('chat.worktree.chip.changesValue', {
            files: worktree.changes,
            added: worktree.insertions ?? 0,
            removed: worktree.deletions ?? 0,
          });

  return (
    <>
      <dl className={styles.facts}>
        <dt>{t('chat.worktree.chip.branch')}</dt>
        <dd className={worktree.isGuessed ? undefined : styles.mono}>{branch}</dd>
        {base !== null && (
          <>
            <dt>{t('chat.worktree.chip.base')}</dt>
            <dd>{base}</dd>
          </>
        )}
        <dt>{t('chat.worktree.chip.path')}</dt>
        <dd className={styles.path}>{places.shown(worktree.path)}</dd>
        <dt>{t('chat.worktree.chip.changes')}</dt>
        <dd className={styles.changes}>{changes}</dd>
      </dl>
      <div className={styles.actions}>
        <ChatButton
          size="small"
          onPress={() => {
            places.openShell(worktree.path);
            onClose();
          }}
        >
          {t('chat.worktree.list.openShell')}
        </ChatButton>
        <ChatButton
          size="small"
          onPress={() => {
            places.openEditor(worktree.path);
            onClose();
          }}
        >
          {t('chat.worktree.list.openEditor')}
        </ChatButton>
        <ChatButton
          size="small"
          onPress={() => void places.copyPath(worktree.path).then(() => setIsCopied(true))}
        >
          {isCopied ? t('common.copied') : t('chat.worktree.list.copyPath')}
        </ChatButton>
      </div>
    </>
  );
}

/**
 * In the row under the message box while the session is in a worktree: its name, and on a press
 * what there is to know about it and where it can be opened.
 */
export function WorktreeChip({
  tabId,
  isOpen,
  onOpenChange,
}: {
  tabId: string;
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
}) {
  const { t } = useTranslation();
  const worktree = useChatStore((state) => state.chats[tabId]?.worktree ?? null);
  const isIn = worktree !== null;
  const [isReading, setIsReading] = useState(false);

  // What has changed is read again each time the panel opens; it says so from its first frame.
  useLayoutEffect(() => {
    if (!isOpen || !isIn) return;
    let isLive = true;
    setIsReading(true);
    void refreshSessionWorktree(tabId).finally(() => {
      if (isLive) setIsReading(false);
    });
    return () => {
      isLive = false;
    };
  }, [isOpen, isIn, tabId]);

  // Claude left the worktree with the panel open: it must not come back by itself later.
  useEffect(() => {
    if (isOpen && !isIn) onOpenChange(false);
  }, [isOpen, isIn, onOpenChange]);

  if (!worktree) return null;
  const label = t('chat.worktree.chip.label', { name: worktree.name });
  return (
    <DialogTrigger isOpen={isOpen} onOpenChange={onOpenChange}>
      <ChatTooltip content={label} isDisabled={isOpen}>
        <Button className={styles.chip} aria-label={label}>
          <GitBranch {...ICON_SM} className={styles.glyph} />
          <span className={styles.name}>{shortName(worktree.name)}</span>
        </Button>
      </ChatTooltip>
      <ChatPopover placement="top start" offset={7} width={300}>
        <Dialog className={styles.panel} aria-label={label}>
          <WorktreeFacts
            tabId={tabId}
            worktree={worktree}
            isReading={isReading}
            onClose={() => onOpenChange(false)}
          />
        </Dialog>
      </ChatPopover>
    </DialogTrigger>
  );
}
