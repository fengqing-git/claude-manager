import { ChevronDown, ChevronUp } from 'lucide-react';
import { useState } from 'react';
import { Button as AriaButton } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { StoreComment, StoreMember } from '@/ipc/types';
import { Spinner } from '@/ui/Spinner';
import { AuthorBadge } from '../badges';
import styles from './Comment.module.css';
import { type CommentActions, CommentBody, PendingBody } from './CommentBody';
import { communityErrorText } from './communityErrors';
import { type PendingComment, useReplies } from './useComments';

/** The replies under a comment: folded under 「展開 N 則回覆」 until asked for, oldest first. */
function Thread({
  slug,
  comment,
  now,
  pending,
  me,
  actions,
}: {
  slug: string;
  comment: StoreComment;
  now: number;
  pending: readonly PendingComment[];
  me: StoreMember | null;
  actions: CommentActions;
}) {
  const { t, i18n } = useTranslation();
  const [isOpen, setOpen] = useState(false);
  const replies = useReplies(slug, comment.id, isOpen);
  const shown = isOpen ? (replies.data ?? []) : [];
  if (comment.replies === 0 && pending.length === 0 && shown.length === 0) return null;

  return (
    <div className={styles.thread}>
      {shown.length > 0 && (
        <ul
          className={styles.replies}
          aria-label={t('storeCommunity.comment.repliesTo', { name: comment.author?.name ?? '' })}
        >
          {shown.map((reply) => (
            <li key={reply.id}>
              <article className={styles.replyItem}>
                <CommentBody comment={reply} isReply now={now} actions={actions} />
              </article>
            </li>
          ))}
        </ul>
      )}
      {me && pending.length > 0 && (
        <ul className={styles.replies} aria-label={t('storeCommunity.comment.sendingList')}>
          {pending.map((reply) => (
            <li key={reply.submittedAt}>
              <article className={styles.replyItem} data-pending>
                <PendingBody text={reply.text} author={me} replyTo={reply.replyTo} isReply />
              </article>
            </li>
          ))}
        </ul>
      )}
      <div className={styles.toggles}>
        {!isOpen && comment.replies > 0 && (
          <AriaButton
            className={styles.toggle}
            data-rule
            onPress={() => setOpen(true)}
            aria-expanded={false}
            aria-label={
              comment.authorReplied
                ? t('storeCommunity.comment.showRepliesAuthor', { count: comment.replies })
                : undefined
            }
          >
            {t('storeCommunity.comment.showReplies', { count: comment.replies })}
            <ChevronDown aria-hidden="true" />
            {comment.authorReplied && (
              <AuthorBadge>{t('storeCommunity.comment.authorReplied')}</AuthorBadge>
            )}
          </AriaButton>
        )}
        {isOpen && replies.isPending && (
          <Spinner size="small" label={t('storeCommunity.comment.loadingReplies')} />
        )}
        {isOpen && replies.isError && (
          <span className={styles.threadError} role="alert">
            {communityErrorText(replies.error, t, i18n.language)}
            <AriaButton className={styles.toggle} onPress={() => void replies.refetch()}>
              {t('common.retry')}
            </AriaButton>
          </span>
        )}
        {isOpen && replies.hasNextPage && (
          <AriaButton
            className={styles.toggle}
            data-rule
            isDisabled={replies.isFetchingNextPage}
            onPress={() => void replies.fetchNextPage()}
          >
            {t('storeCommunity.comment.moreReplies')}
            {replies.isFetchingNextPage ? (
              <Spinner size="small" />
            ) : (
              <ChevronDown aria-hidden="true" />
            )}
          </AriaButton>
        )}
        {isOpen && !replies.isPending && (
          <AriaButton
            className={styles.toggle}
            data-rule={!replies.hasNextPage || undefined}
            aria-expanded
            onPress={() => setOpen(false)}
          >
            {t('storeCommunity.comment.hideReplies')}
            <ChevronUp aria-hidden="true" />
          </AriaButton>
        )}
      </div>
    </div>
  );
}

/** A first-level comment with its thread; the pinned one sits on a glass card. */
export function CommentItem({
  slug,
  comment,
  now,
  pending,
  me,
  actions,
}: {
  slug: string;
  comment: StoreComment;
  now: number;
  /** Replies to it still on their way. */
  pending: readonly PendingComment[];
  me: StoreMember | null;
  actions: CommentActions;
}) {
  const { t } = useTranslation();
  return (
    <li>
      <article
        className={styles.comment}
        data-pinned={comment.pinned || undefined}
        aria-label={
          comment.author
            ? t('storeCommunity.comment.label', { name: comment.author.name })
            : t('storeCommunity.comment.removed')
        }
      >
        <CommentBody comment={comment} isReply={false} now={now} actions={actions} />
        <Thread
          slug={slug}
          comment={comment}
          now={now}
          pending={pending}
          me={me}
          actions={actions}
        />
      </article>
    </li>
  );
}
