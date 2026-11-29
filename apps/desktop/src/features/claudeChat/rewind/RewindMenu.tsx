import { RotateCcw } from 'lucide-react';
import { useId, useState } from 'react';
import { Menu, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { showToast } from '@/ui/Toast';
import type { Draft } from '../branch/branchActions';
import { useChatStore } from '../chatStore';
import { ChatIconButton } from '../kit/ChatButton';
import { ChatMenuItem, ChatMenuSeparator, ChatPopover, menuClass } from '../kit/ChatMenu';
import { ConfirmDialog } from '../kit/ConfirmDialog';
import { ICON_SM } from '../kit/icons';
import styles from './RewindMenu.module.css';
import { type RewindKind, type RewindPoint, rewind } from './rewindActions';

const EXCERPT_CHARS = 40;
const KINDS: readonly RewindKind[] = ['both', 'conversation', 'files'];

/** The start of the prompt, enough to find it again in the terminal's `/rewind` menu. */
export function promptExcerpt(text: string): string {
  const characters = Array.from(text.replace(/\s+/g, ' ').trim());
  if (characters.length === 0) return '…';
  const excerpt = characters.slice(0, EXCERPT_CHARS).join('');
  return characters.length > EXCERPT_CHARS ? `${excerpt}…` : excerpt;
}

export function useRunningTasks(tabId: string): number {
  return useChatStore(
    (state) => state.chats[tabId]?.tasks.filter((task) => task.state === 'running').length ?? 0,
  );
}

/**
 * Going back to before a prompt: the conversation, its files, or both. Files are restored by the
 * CLI's own `/rewind` in the terminal; the conversation by a copy of the session up to there.
 */
export function RewindMenu({
  tabId,
  point,
  canCopySession,
  placement,
  isDisabled,
  readDraft,
  onWorking,
}: {
  tabId: string;
  point: RewindPoint;
  /** This CLI's session file can be copied: going back in the conversation is possible. */
  canCopySession: boolean;
  placement: 'bottom start' | 'bottom end';
  isDisabled: boolean;
  readDraft: () => Draft | null;
  onWorking: (isWorking: boolean) => void;
}) {
  const { t } = useTranslation();
  const limit = useId();
  const runningTasks = useRunningTasks(tabId);
  const [asks, setAsks] = useState<RewindKind | null>(null);
  const isSaved = point.ref !== undefined;
  const hasConversation = canCopySession && isSaved;

  const run = async (kind: RewindKind) => {
    onWorking(true);
    try {
      const result = await rewind(tabId, point, kind, kind === 'conversation' ? readDraft() : null);
      if (result !== 'failed') return;
      if (kind === 'conversation') {
        showToast({
          title: t('chat.branch.failed'),
          description: t('chat.branch.failedLead'),
          tone: 'warn',
        });
      } else {
        showToast({ title: t('chat.rewind.handoverFailed'), tone: 'warn' });
      }
    } finally {
      onWorking(false);
    }
  };

  const pick = (kind: RewindKind) => {
    // Going back in the conversation alone starts Claude again; only running tasks need a word.
    if (kind === 'conversation' && runningTasks === 0) void run(kind);
    else setAsks(kind);
  };

  const detail = (kind: RewindKind) => {
    if (kind !== 'files' && canCopySession && !isSaved) return t('chat.rewind.notSaved');
    return t(`chat.rewind.${kind}Detail`);
  };

  return (
    <>
      <MenuTrigger>
        <ChatIconButton
          label={t('chat.branch.rewind')}
          size="small"
          isMuted
          isDisabled={isDisabled}
          icon={<RotateCcw {...ICON_SM} />}
        />
        <ChatPopover placement={placement} offset={4} width={300}>
          <Menu
            aria-label={t('chat.rewind.menu')}
            aria-describedby={limit}
            className={menuClass}
            disabledKeys={hasConversation ? [] : ['both', 'conversation']}
            onAction={(key) => {
              const kind = KINDS.find((entry) => entry === key);
              if (kind) pick(kind);
            }}
          >
            {KINDS.map((kind) => (
              <ChatMenuItem
                key={kind}
                id={kind}
                label={t(`chat.rewind.${kind}`)}
                description={detail(kind)}
              />
            ))}
          </Menu>
          <ChatMenuSeparator />
          <p id={limit} className={styles.limit}>
            {t('chat.rewind.limit')}
          </p>
        </ChatPopover>
      </MenuTrigger>
      <ConfirmDialog
        isOpen={asks === 'files' || asks === 'both'}
        title={t('chat.rewind.handoverTitle')}
        body={t('chat.rewind.handoverBody', { prompt: promptExcerpt(point.text) })}
        confirmLabel={t('chat.rewind.handoverConfirm')}
        onOpenChange={(isOpen) => !isOpen && setAsks(null)}
        onConfirm={() => {
          if (asks) void run(asks);
        }}
      />
      <ConfirmDialog
        isOpen={asks === 'conversation'}
        title={t('chat.branch.rewindTitle')}
        body={t('chat.branch.rewindBody', { count: runningTasks })}
        confirmLabel={t('chat.branch.rewindConfirm')}
        isDanger
        onOpenChange={(isOpen) => !isOpen && setAsks(null)}
        onConfirm={() => void run('conversation')}
      />
    </>
  );
}
