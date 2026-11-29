import { useTranslation } from 'react-i18next';
import { MessageActions } from '@/features/claudeChat/branch/MessageActions';
import { ChatImages } from '@/features/claudeChat/ChatImages';
import type { ChatItem } from '@/features/claudeChat/chatModel';
import { modelLabel } from '@/features/claudeChat/modelCatalog';
import { ROLE_MODELS } from '@/features/teams/settings/roles/roleLine';
import type { Team, TeamGoal } from '@/ipc/types';
import { RoleAvatar } from '../roles/RoleAvatar';
import { useWhen } from '../words';
import { useItemTime } from './itemTimes';
import { leadAt, leadChoice } from './leadLine';
import type { SayHeadRow } from './leadRows';
import styles from './TalkRows.module.css';

type UserItem = Extract<ChatItem, { kind: 'user' }>;

/**
 * Where 監工 starts to answer: its tile, 「監工」, and who answers on what model the first time
 * (and after 監工 changed), else when.
 */
export function SayHead({
  chatKey,
  team,
  goal,
  head,
  isNew = false,
}: {
  chatKey: string;
  team: Team;
  goal: TeamGoal;
  head: SayHeadRow;
  /** 監工 just started to answer: the head comes in with its words. */
  isNew?: boolean;
}) {
  const { t } = useTranslation();
  const when = useWhen();
  const at = useItemTime(chatKey, head.say.item);
  const choice = leadChoice(team, leadAt(goal, at));
  let meta: string | null = null;
  if (head.say.namesWho) {
    const parts = [choice.lead?.name, choice.model ? modelLabel(choice.model, ROLE_MODELS) : null];
    meta = parts.filter(Boolean).join(' · ') || null;
  } else if (at !== null) {
    meta = when.clock(at);
  }
  return (
    <div className={styles.head} data-say-head data-arrived={isNew || undefined}>
      {choice.role ? (
        <RoleAvatar team={team.id} role={choice.role} size="medium" className={styles.tile} />
      ) : (
        <span className={styles.tile} aria-hidden="true" />
      )}
      <span className={styles.name}>{t('teams.talk.lead')}</span>
      {meta && <span className={styles.meta}>{meta}</span>}
    </div>
  );
}

/** What the person said, on the right, with when under it. */
export function OwnerBubble({
  tabId,
  item,
  onCopy,
  isNew = false,
}: {
  tabId: string;
  item: UserItem;
  onCopy: (text: string) => void;
  /** Just said: it comes in gently, unless it settles in from the queue. */
  isNew?: boolean;
}) {
  const when = useWhen();
  const at = useItemTime(tabId, item.id);
  return (
    <div
      className={styles.owner}
      data-item-id={item.id}
      data-from-queue={item.fromQueue}
      data-arrived={(isNew && !item.fromQueue) || undefined}
    >
      <ChatImages tabId={tabId} images={item.images} saved={item.savedImages} />
      {item.text && <div className={styles.bubble}>{item.text}</div>}
      <div className={styles.ownerMeta}>
        <MessageActions
          tabId={tabId}
          text={item.text}
          target={{ kind: 'prompt', id: item.id, ref: item.ref }}
          className={styles.actions}
          onCopy={onCopy}
        />
        {at !== null && <span className={styles.time}>{when.clock(at)}</span>}
      </div>
    </div>
  );
}
