import { Ellipsis, EyeOff, Flag, Heart, Pin, Trash } from 'lucide-react';
import { Button as AriaButton, MenuTrigger, ToggleButton } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { StoreComment, StoreMember } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { Chip } from '@/ui/Chip';
import { IconButton } from '@/ui/IconButton';
import { Menu, MenuItem } from '@/ui/Menu';
import { Spinner } from '@/ui/Spinner';
import { AuthorBadge } from '../badges';
import styles from './Comment.module.css';
import { commentTime } from './commentTime';
import { PersonAvatar } from './PersonAvatar';
import { Stars } from './Stars';

export interface CommentActions {
  onReply: (comment: StoreComment) => void;
  onLike: (comment: StoreComment) => void;
  onDelete: (comment: StoreComment) => void;
  onReport: (comment: StoreComment) => void;
}

/** 「回覆 @某人：」 before a reply to a reply; the name is plain text, never a link. */
function ReplyLead({ to }: { to: StoreMember }) {
  const { t } = useTranslation();
  return (
    <>
      <span className={styles.replyLead}>{t('storeCommunity.comment.replyLead')} </span>
      <span className={styles.at}>@{to.name}</span>
      {t('storeCommunity.comment.replyColon')}
    </>
  );
}

/**
 * One comment or reply: who wrote it, what they wrote as plain text, when, and what can be done
 * with it. Its own row of the grid lives with the thread under it.
 */
export function CommentBody({
  comment,
  isReply,
  now,
  actions,
}: {
  comment: StoreComment;
  isReply: boolean;
  now: number;
  actions: CommentActions;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const avatarSize = isReply ? 24 : 32;

  if (comment.state === 'removed' || !comment.author) {
    return (
      <>
        <div className={styles.avatar}>
          <span
            className={styles.removedAvatar}
            style={{ width: avatarSize, height: avatarSize }}
          />
        </div>
        <p className={styles.removed}>{t('storeCommunity.comment.removed')}</p>
      </>
    );
  }

  const { author } = comment;
  const isHidden = comment.state === 'hidden';
  const menuLabel = t('storeCommunity.comment.menu', { name: author.name });
  const canReport = !comment.mine;
  return (
    <>
      <div className={styles.avatar}>
        <PersonAvatar member={author} size={avatarSize} />
      </div>
      <div className={styles.head}>
        <span className={styles.name}>{author.name}</span>
        {author.isAuthor && <AuthorBadge />}
        {author.stars !== null && !author.isAuthor && (
          <Stars
            value={author.stars}
            size="tiny"
            label={t('storeCommunity.gave', { count: author.stars })}
            className={styles.stars}
          />
        )}
        {comment.pinned && (
          <span className={styles.pinned}>
            <Pin aria-hidden="true" />
            {t('storeCommunity.comment.pinned')}
          </span>
        )}
        {isHidden && (
          <Chip variant="warn" icon={<EyeOff />} className={styles.hiddenChip}>
            {t('storeCommunity.comment.hidden')}
          </Chip>
        )}
      </div>
      <p className={styles.text} data-hidden={isHidden || undefined}>
        {comment.replyTo && <ReplyLead to={comment.replyTo} />}
        {comment.text}
      </p>
      {isHidden && <p className={styles.hiddenNote}>{t('storeCommunity.comment.hiddenNote')}</p>}
      <div className={styles.foot}>
        <time dateTime={comment.createdAt}>{commentTime(comment.createdAt, now, format)}</time>
        {!isHidden && (
          <AriaButton
            className={styles.replyButton}
            aria-label={t('storeCommunity.comment.replyTo', { name: author.name })}
            onPress={() => actions.onReply(comment)}
          >
            {t('storeCommunity.comment.reply')}
          </AriaButton>
        )}
        <MenuTrigger>
          <IconButton
            size="small"
            variant="plain"
            label={menuLabel}
            icon={<Ellipsis />}
            className={styles.more}
          />
          <Menu aria-label={menuLabel}>
            {comment.mine ? (
              <MenuItem
                id="delete"
                icon={<Trash />}
                isDestructive
                onAction={() => actions.onDelete(comment)}
              >
                {t('storeCommunity.action.delete')}
              </MenuItem>
            ) : (
              canReport && (
                <MenuItem id="report" icon={<Flag />} onAction={() => actions.onReport(comment)}>
                  {t('storeCommunity.action.report')}
                </MenuItem>
              )
            )}
          </Menu>
        </MenuTrigger>
      </div>
      {!isHidden && (
        <div className={styles.like}>
          <ToggleButton
            className={styles.heart}
            isSelected={comment.liked}
            aria-label={t('storeCommunity.comment.like', { count: comment.likes })}
            onChange={() => actions.onLike(comment)}
          >
            <Heart className={styles.heartIcon} aria-hidden="true" />
            <span aria-hidden="true">{format.number(comment.likes)}</span>
          </ToggleButton>
        </div>
      )}
    </>
  );
}

/** A comment on its way: the person's own words, until the store answers. */
export function PendingBody({
  text,
  author,
  replyTo,
  isReply,
}: {
  text: string;
  author: StoreMember;
  replyTo: StoreMember | null;
  isReply: boolean;
}) {
  const { t } = useTranslation();
  return (
    <>
      <div className={styles.avatar}>
        <PersonAvatar member={author} size={isReply ? 24 : 32} />
      </div>
      <div className={styles.head}>
        <span className={styles.name}>{author.name}</span>
      </div>
      <p className={styles.text}>
        {replyTo && <ReplyLead to={replyTo} />}
        {text}
      </p>
      <div className={styles.foot}>
        <span className={styles.sending}>
          <Spinner size="small" />
          {t('storeCommunity.comment.sending')}
        </span>
      </div>
    </>
  );
}
