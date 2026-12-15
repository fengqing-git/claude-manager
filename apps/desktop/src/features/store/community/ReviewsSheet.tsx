import { Ellipsis, Flag, Pencil } from 'lucide-react';
import { useState } from 'react';
import { MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { StoreReportTarget, StoreReview } from '@/ipc/types';
import { useFormat, useNow } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { Chip } from '@/ui/Chip';
import { IconButton } from '@/ui/IconButton';
import { InlineError } from '@/ui/InlineError';
import { Menu, MenuItem } from '@/ui/Menu';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { Spinner } from '@/ui/Spinner';
import { commentTime } from './commentTime';
import { communityErrorText } from './communityErrors';
import { PersonAvatar } from './PersonAvatar';
import { ReportDialog } from './ReportDialog';
import styles from './ReviewsSheet.module.css';
import { Stars } from './Stars';
import { useReviews } from './useRatings';

function ReviewItem({
  review,
  now,
  onEdit,
  onReport,
}: {
  review: StoreReview;
  now: number;
  onEdit: () => void;
  onReport: () => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const menuLabel = t('storeCommunity.reviews.menu', { name: review.user.name });
  return (
    <li className={styles.review}>
      <PersonAvatar member={review.user} size={28} className={styles.avatar} />
      <div className={styles.head}>
        <span className={styles.name}>{review.user.name}</span>
        {review.mine && <Chip className={styles.mine}>{t('storeCommunity.you')}</Chip>}
        <Stars
          value={review.stars}
          size="tiny"
          label={t('storeCommunity.gave', { count: review.stars })}
        />
        <span className={styles.time}>
          <time dateTime={review.updatedAt}>{commentTime(review.updatedAt, now, format)}</time>
        </span>
      </div>
      <p className={styles.text}>{review.text}</p>
      <div className={styles.actions}>
        {review.mine ? (
          <IconButton
            size="small"
            variant="plain"
            label={t('storeCommunity.reviews.edit')}
            icon={<Pencil />}
            onPress={onEdit}
          />
        ) : (
          <MenuTrigger>
            <IconButton size="small" variant="plain" label={menuLabel} icon={<Ellipsis />} />
            <Menu aria-label={menuLabel}>
              <MenuItem id="report" icon={<Flag />} onAction={onReport}>
                {t('storeCommunity.action.report')}
              </MenuItem>
            </Menu>
          </MenuTrigger>
        )}
      </div>
    </li>
  );
}

/** Everyone's written ratings, newest first. */
export function ReviewsSheet({
  slug,
  title,
  onEditMine,
  ...props
}: ModalProps & { slug: string; title: string; onEditMine: () => void }) {
  const { t, i18n } = useTranslation();
  const reviews = useReviews(slug, props.isOpen);
  const now = useNow(60_000, props.isOpen);
  const [report, setReport] = useState<{ target: StoreReportTarget; open: boolean } | null>(null);

  return (
    <Sheet
      {...props}
      size="medium"
      title={title}
      footer={(close) => (
        <Button variant="primary" onPress={close}>
          {t('common.done')}
        </Button>
      )}
    >
      {reviews.isPending ? (
        <div className={styles.status}>
          <Spinner label={t('storeCommunity.reviews.loading')} />
        </div>
      ) : reviews.isError && !reviews.data ? (
        <InlineError
          title={communityErrorText(reviews.error, t, i18n.language)}
          actions={
            <Button size="small" onPress={() => void reviews.refetch()}>
              {t('common.retry')}
            </Button>
          }
        />
      ) : reviews.data.length === 0 ? (
        <p className={styles.empty}>{t('storeCommunity.reviews.empty')}</p>
      ) : (
        <>
          <ul className={styles.list} aria-label={title}>
            {reviews.data.map((review) => (
              <ReviewItem
                key={review.user.id}
                review={review}
                now={now}
                onEdit={() => {
                  props.onOpenChange(false);
                  onEditMine();
                }}
                onReport={() =>
                  setReport({ target: { kind: 'rating', slug, user: review.user.id }, open: true })
                }
              />
            ))}
          </ul>
          {reviews.hasNextPage && (
            <Button
              className={styles.more}
              isPending={reviews.isFetchingNextPage}
              onPress={() => void reviews.fetchNextPage()}
            >
              {t('storeCommunity.reviews.more')}
            </Button>
          )}
          {reviews.isFetchNextPageError && (
            <p className={styles.moreError} role="alert">
              {communityErrorText(reviews.error, t, i18n.language)}
            </p>
          )}
        </>
      )}
      {report && (
        <ReportDialog
          key={JSON.stringify(report.target)}
          target={report.target}
          isOpen={report.open}
          onOpenChange={(open) => setReport({ ...report, open })}
        />
      )}
    </Sheet>
  );
}
