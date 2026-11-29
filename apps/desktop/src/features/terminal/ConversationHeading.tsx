import { Folder, GitBranch, Laptop } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useTabWorktree } from '@/features/claudeChat/worktree/worktreeStore';
import { tildePath } from '@/lib/paths';
import styles from './ConversationHeading.module.css';
import { useConversationLabel } from './conversationLabel';
import type { TerminalTab } from './terminalStore';

/** The conversation on screen, named in the card's bar, with where it works once it has a title. */
export function ConversationHeading({ id, tab }: { id: string; tab: TerminalTab }) {
  const { t } = useTranslation();
  const worktree = useTabWorktree(tab.id);
  const { title, place, isNamed, isThisComputer } = useConversationLabel(tab);
  const kind = tab.kind === 'claude' ? null : t('tabs.sessionKindShell');
  return (
    <div className={styles.heading}>
      <h2 id={id} className={styles.title} title={title}>
        {kind && <span className="visually-hidden">{`${kind}${t('common.listSeparator')}`}</span>}
        {title}
      </h2>
      {isNamed && (
        <span className={styles.place} title={tildePath(tab.cwd)}>
          {worktree ? (
            <GitBranch aria-hidden="true" />
          ) : isThisComputer ? (
            <Laptop aria-hidden="true" />
          ) : (
            <Folder aria-hidden="true" />
          )}
          <span className={styles.placeName}>{place}</span>
        </span>
      )}
    </div>
  );
}
