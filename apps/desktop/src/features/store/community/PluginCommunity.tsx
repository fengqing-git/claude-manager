import { useQueryClient } from '@tanstack/react-query';
import { MessagesSquare, Trash } from 'lucide-react';
import { type ReactNode, useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { toApiError } from '@/ipc/errors';
import { useAuthStatus } from '@/ipc/queries';
import type { StoreComment, StoreCommentSort, StoreMember, StoreReportTarget } from '@/ipc/types';
import { useNow } from '@/lib/useFormat';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { SegmentedControl } from '@/ui/SegmentedControl';
import { Spinner } from '@/ui/Spinner';
import { showToast } from '@/ui/Toast';
import commentStyles from './Comment.module.css';
import type { CommentActions } from './CommentBody';
import { PendingBody } from './CommentBody';
import { CommentItem } from './CommentItem';
import { Composer } from './Composer';
import { communityErrorText, isClosedError } from './communityErrors';
import { communityKeys } from './communityKeys';
import { tidyText } from './memberText';
import styles from './PluginCommunity.module.css';
import { ReportDialog } from './ReportDialog';
import {
  useAddComment,
  useComments,
  useLikeComment,
  usePendingComments,
  useRemoveComment,
} from './useComments';

/**
 * A plugin's comments: first-level ones with their replies folded under them, the developer's
 * pinned one first, sorted by 熱門 or 最新, and a composer that stays at the foot. What members
 * wrote shows as plain text.
 */
export function PluginCommunity({
  slug,
  count,
}: {
  slug: string;
  /** Comments and replies in all, as the plugin's page counts them. */
  count?: number;
}) {
  const { t, i18n } = useTranslation();
  const cache = useQueryClient();
  const titleId = useId();
  const now = useNow(60_000);
  const [sort, setSort] = useState<StoreCommentSort>('hot');
  const comments = useComments(slug, sort);
  const pending = usePendingComments(slug);
  const user = useAuthStatus().data?.user;
  const me: StoreMember | null = user ? { id: user.id, name: user.username || user.email } : null;

  const [draft, setDraft] = useState('');
  const [replyTo, setReplyTo] = useState<StoreComment | null>(null);
  const [sendError, setSendError] = useState<string | null>(null);
  const input = useRef<HTMLTextAreaElement>(null);
  const [deleting, setDeleting] = useState<{ comment: StoreComment; open: boolean } | null>(null);
  const [reporting, setReporting] = useState<{ target: StoreReportTarget; open: boolean } | null>(
    null,
  );

  const explain = (error: unknown) => communityErrorText(error, t, i18n.language);
  const add = useAddComment(slug, (error, failed) => {
    // What was sent comes back into the composer, unless something new is being written.
    setDraft((current) => (current.trim() ? current : failed.text));
    setReplyTo((current) => current ?? failed.parent ?? null);
    setSendError(explain(error));
  });
  const like = useLikeComment(slug, (error) => showToast({ title: explain(error), tone: 'error' }));
  const remove = useRemoveComment(slug, (error) =>
    showToast({ title: explain(error), tone: 'error' }),
  );

  const actions: CommentActions = {
    onReply: (comment) => {
      setReplyTo(comment);
      setSendError(null);
      input.current?.focus();
    },
    onLike: like,
    onDelete: (comment) => setDeleting({ comment, open: true }),
    onReport: (comment) =>
      setReporting({ target: { kind: 'comment', id: comment.id }, open: true }),
  };

  const send = () => {
    const text = tidyText(draft);
    if (!text) return;
    setSendError(null);
    add.mutate({ text, parent: replyTo ?? undefined });
    setDraft('');
    setReplyTo(null);
  };

  const pendingRoots = pending.filter((item) => item.root === null);
  const pendingReplies = (root: string) => pending.filter((item) => item.root === root);
  const closed = comments.isError && !comments.data;

  let list: ReactNode;
  if (comments.isPending) {
    list = (
      <div className={styles.status}>
        <Spinner label={t('storeCommunity.comments.loading')} />
      </div>
    );
  } else if (closed) {
    const error = comments.error;
    list = (
      <div className={styles.status} role="status">
        <p className={styles.statusText}>{explain(error)}</p>
        {!isClosedError(error) && (
          <Button size="small" onPress={() => void comments.refetch()}>
            {t('common.retry')}
          </Button>
        )}
      </div>
    );
  } else {
    const items = comments.data ?? [];
    const nextFailed = comments.isFetchNextPageError;
    const badCursor = nextFailed && toApiError(comments.error).code === 'invalid_request';
    list = (
      <>
        {items.length === 0 && pendingRoots.length === 0 ? (
          <div className={styles.empty}>
            <MessagesSquare aria-hidden="true" />
            <p>{t('storeCommunity.comments.empty')}</p>
          </div>
        ) : (
          <ul className={styles.list} aria-labelledby={titleId}>
            {me &&
              pendingRoots.map((item) => (
                <li key={item.submittedAt}>
                  <article className={commentStyles.comment} data-pending>
                    <PendingBody text={item.text} author={me} replyTo={null} isReply={false} />
                  </article>
                </li>
              ))}
            {items.map((comment) => (
              <CommentItem
                key={comment.id}
                slug={slug}
                comment={comment}
                now={now}
                pending={pendingReplies(comment.id)}
                me={me}
                actions={actions}
              />
            ))}
          </ul>
        )}
        {comments.hasNextPage && !nextFailed && (
          <Button
            className={styles.more}
            isPending={comments.isFetchingNextPage}
            onPress={() => void comments.fetchNextPage()}
          >
            {t('storeCommunity.comments.more')}
          </Button>
        )}
        {nextFailed && (
          <div className={styles.moreError} role="alert">
            <span>{explain(comments.error)}</span>
            <Button
              size="small"
              onPress={() =>
                badCursor
                  ? void cache.resetQueries({ queryKey: communityKeys.comments(slug, sort) })
                  : void comments.fetchNextPage()
              }
            >
              {t('common.retry')}
            </Button>
          </div>
        )}
      </>
    );
  }

  return (
    <section className={styles.block} aria-labelledby={titleId}>
      <header className={styles.head}>
        <h2 id={titleId} className={styles.title}>
          {t('storeCommunity.comments.title')}
          {count !== undefined && (
            <span className={styles.count}>
              <span className="visually-hidden">
                {t('storeCommunity.comments.countLabel', { count })}
              </span>
              <span aria-hidden="true">{count}</span>
            </span>
          )}
        </h2>
        {!closed && (
          <SegmentedControl
            aria-label={t('storeCommunity.comments.sort')}
            className={styles.sort}
            value={sort}
            onChange={setSort}
            segments={[
              { id: 'hot', label: t('storeCommunity.comments.hot') },
              { id: 'new', label: t('storeCommunity.comments.new') },
            ]}
          />
        )}
      </header>
      {list}
      {!closed && !comments.isPending && (
        <Composer
          value={draft}
          onChange={(value) => {
            setDraft(value);
            if (sendError) setSendError(null);
          }}
          replyTo={replyTo?.author?.name ?? null}
          onCancelReply={() => setReplyTo(null)}
          onSend={send}
          error={sendError}
          inputRef={input}
        />
      )}

      {deleting && (
        <AlertDialog
          isOpen={deleting.open}
          onOpenChange={(open) => setDeleting({ ...deleting, open })}
          tone="danger"
          icon={<Trash />}
          title={t('storeCommunity.delete.title')}
          actions={(close) => (
            <>
              <Button autoFocus onPress={close}>
                {t('common.cancel')}
              </Button>
              <Button
                variant="destructive"
                onPress={() => {
                  remove.mutate(deleting.comment);
                  close();
                }}
              >
                {t('storeCommunity.action.delete')}
              </Button>
            </>
          )}
        >
          {deleting.comment.root === null && deleting.comment.replies > 0
            ? t('storeCommunity.delete.withReplies')
            : t('storeCommunity.delete.message')}
        </AlertDialog>
      )}
      {reporting && (
        <ReportDialog
          key={JSON.stringify(reporting.target)}
          target={reporting.target}
          isOpen={reporting.open}
          onOpenChange={(open) => setReporting({ ...reporting, open })}
        />
      )}
    </section>
  );
}
