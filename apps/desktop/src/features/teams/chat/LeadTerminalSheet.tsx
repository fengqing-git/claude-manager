import { Keyboard, SquareTerminal, X } from 'lucide-react';
import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { PANE_SWITCH_KEYS } from '@/features/claudeChat/ChatPaneSwitch';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { useCloseMenu } from '@/features/claudeChat/useCloseMenu';
import { useTeamGoals } from '@/ipc/teamsQueries';
import type { Team, TeamGoal } from '@/ipc/types';
import { IconButton } from '@/ui/IconButton';
import { KeyHint } from '@/ui/KeyHint';
import { SlideOver } from '../sheets/SlideOver';
import { LeadTerminal, type LeadTerminalPhase } from './LeadTerminal';
import styles from './LeadTerminalSheet.module.css';
import { leadChatKey } from './leadChat';
import { TalkButton } from './TalkButton';

const TONE: Readonly<Record<LeadTerminalPhase, 'run' | 'idle'>> = {
  connecting: 'idle',
  live: 'run',
  gone: 'idle',
};

/**
 * 監工's own terminal for one goal, in a sheet over the page: where Claude Code's menus and
 * dialogs the chat cannot show are answered. Ctrl+` goes back to the conversation, as it flips a
 * chat tab's two views; Esc stays the terminal's while it has the keys.
 */
export function LeadTerminalSheet({
  team,
  goal,
  isOpen,
  onClose,
}: {
  team: Team;
  goal: string;
  /** Kept false a moment after closing, while the sheet slides away. */
  isOpen: boolean;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const { data: goals } = useTeamGoals(team.id);
  const shown = goals?.find((one) => one.id === goal);
  return (
    <SlideOver
      isOpen={isOpen}
      onOpenChange={(open) => !open && onClose()}
      label={t('teams.terminal.label', { title: shown?.title ?? '' })}
      width={780}
    >
      {(close) => <LeadTerminalView goal={shown} isOpen={isOpen} onClose={close} />}
    </SlideOver>
  );
}

function LeadTerminalView({
  goal,
  isOpen,
  onClose,
}: {
  goal: TeamGoal | undefined;
  isOpen: boolean;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const [phase, setPhase] = useState<LeadTerminalPhase>('connecting');
  const chatKey = goal ? leadChatKey(goal.id) : '';
  const hasMenu = useChatStore((state) => state.chats[chatKey]?.terminalMenu === true);
  const menu = useCloseMenu(chatKey);
  const name = goal?.lead?.name ?? t('teams.composer.lead');
  const host = goal?.chat ? goal.host : undefined;
  const instance = goal?.chat?.instance;
  const shownPhase: LeadTerminalPhase = host && instance ? phase : 'gone';

  useEffect(() => {
    if (!isOpen) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (!event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return;
      if (event.code !== 'Backquote') return;
      event.preventDefault();
      event.stopPropagation();
      onClose();
    };
    window.addEventListener('keydown', onKeyDown, { capture: true });
    return () => window.removeEventListener('keydown', onKeyDown, { capture: true });
  }, [isOpen, onClose]);

  return (
    <>
      <header className={styles.head}>
        <span className={styles.icon} aria-hidden="true">
          <SquareTerminal size={18} strokeWidth={1.75} />
        </span>
        <div className={styles.titles}>
          <h2 className={styles.title}>{t('teams.terminal.title')}</h2>
          <p className={styles.sub}>
            <span className={styles.lead}>{name}</span>
            {goal?.title && <span className={styles.sep} aria-hidden="true" />}
            {goal?.title && <span className={styles.goal}>{goal.title}</span>}
          </p>
        </div>
        <span className={styles.state} data-tone={TONE[shownPhase]} role="status">
          {shownPhase === 'live' && <span className={styles.pulse} aria-hidden="true" />}
          {shownPhase === 'connecting' ? t('teams.terminal.connecting') : null}
          {shownPhase === 'live' ? t('teams.terminal.live') : null}
          {shownPhase === 'gone' ? t('teams.terminal.ended') : null}
        </span>
        <IconButton label={t('common.close')} icon={<X />} onPress={onClose} />
      </header>
      <div className={styles.screen}>
        {host && instance && goal ? (
          <LeadTerminal
            key={host}
            goal={goal.id}
            host={host}
            instance={instance}
            onPhase={setPhase}
          />
        ) : (
          <p className={styles.gone}>{t('teams.terminal.gone')}</p>
        )}
        {shownPhase === 'gone' && host && <p className={styles.gone}>{t('teams.terminal.gone')}</p>}
      </div>
      <footer className={styles.foot}>
        <Keyboard size={16} strokeWidth={1.7} aria-hidden="true" className={styles.footIcon} />
        <span className={styles.footText}>{t('teams.terminal.note', { name })}</span>
        {hasMenu && (
          <TalkButton
            variant="primary"
            isPending={menu.isPending}
            onPress={() => void menu.close()}
          >
            {t('chat.menu.close')}
          </TalkButton>
        )}
        <TalkButton onPress={onClose}>
          {t('teams.terminal.back')}
          <KeyHint keys={PANE_SWITCH_KEYS} className={styles.key} />
        </TalkButton>
      </footer>
    </>
  );
}
