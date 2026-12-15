import { ChevronRight, EyeOff, Info, Star } from 'lucide-react';
import { type ReactNode, useId, useState } from 'react';
import { Button as AriaButton } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { StoreRatingState } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { Spinner } from '@/ui/Spinner';
import { showToast } from '@/ui/Toast';
import { communityErrorText, isClosedError } from './communityErrors';
import styles from './PluginRatings.module.css';
import { RatingEditor } from './RatingEditor';
import { ReviewsSheet } from './ReviewsSheet';
import { Stars } from './Stars';
import { type RatingDraft, useRateMutations, useRatingState } from './useRatings';

const NO_DRAFT: RatingDraft = { stars: 0, text: '' };

/** The five bars: how many gave each number of stars, five first. */
function Distribution({ state }: { state: StoreRatingState }) {
  const { t } = useTranslation();
  const { locale } = useFormat();
  const { count, stars } = state.rating;
  const percentOf = new Intl.NumberFormat(locale, { style: 'percent', maximumFractionDigits: 0 });
  return (
    <ol className={styles.bars} aria-label={t('storeCommunity.ratings.distribution')}>
      {[5, 4, 3, 2, 1].map((place) => {
        const share = count > 0 ? (stars[place - 1] ?? 0) / count : 0;
        const percent = percentOf.format(share);
        return (
          <li
            key={place}
            className={styles.bar}
            aria-label={t('storeCommunity.ratings.bar', { count: place, percent })}
          >
            <span className={styles.barStars} aria-hidden="true">
              {Array.from({ length: place }, (_, index) => (
                // biome-ignore lint/suspicious/noArrayIndexKey: identical stars, only their number matters
                <Star key={index} />
              ))}
            </span>
            <span className={styles.track} aria-hidden="true">
              <span className={styles.fill} style={{ width: `${share * 100}%` }} />
            </span>
            <span className={styles.percent} aria-hidden="true">
              {percent}
            </span>
          </li>
        );
      })}
    </ol>
  );
}

/** 「你的評分」: stars to start one, the person's own to change it, or why they can't. */
function MyRating({ state, onRate }: { state: StoreRatingState; onRate: (stars: number) => void }) {
  const { t } = useTranslation();
  const [hovered, setHovered] = useState(0);
  const { mine } = state;
  if (mine) {
    return (
      <AriaButton
        className={styles.mine}
        aria-label={t(
          mine.hidden
            ? 'storeCommunity.ratings.mineHiddenLabel'
            : 'storeCommunity.ratings.mineLabel',
          { count: mine.stars },
        )}
        onPress={() => onRate(mine.stars)}
      >
        <span className={styles.mineLabel}>{t('storeCommunity.ratings.mine')}</span>
        <Stars value={mine.stars} size="medium" />
        {mine.hidden && (
          <span className={styles.hiddenMark}>
            <EyeOff aria-hidden="true" />
            {t('storeCommunity.ratings.hidden')}
          </span>
        )}
      </AriaButton>
    );
  }
  if (!state.canRate) {
    return (
      <span className={styles.cannot}>
        <Info aria-hidden="true" />
        {t('storeCommunity.ratings.installFirst')}
      </span>
    );
  }
  return (
    // biome-ignore lint/a11y/useSemanticElements: a group of buttons, not a form field set
    <span
      className={styles.pick}
      role="group"
      aria-label={t('storeCommunity.ratings.mine')}
      onPointerLeave={() => setHovered(0)}
    >
      <span className={styles.mineLabel} aria-hidden="true">
        {t('storeCommunity.ratings.mine')}
      </span>
      {[1, 2, 3, 4, 5].map((stars) => (
        <AriaButton
          key={stars}
          className={styles.pickStar}
          data-on={stars <= hovered || undefined}
          aria-label={t('storeCommunity.rate.stars', { count: stars })}
          onHoverStart={() => setHovered(stars)}
          onFocus={() => setHovered(stars)}
          onBlur={() => setHovered(0)}
          onPress={() => onRate(stars)}
        >
          <Star className={styles.pickIcon} aria-hidden="true" />
        </AriaButton>
      ))}
    </span>
  );
}

/**
 * A plugin's ratings: the average, how the stars spread, the person's own rating, and everyone's
 * written ones. Rating needs the plugin installed once, on any computer.
 */
export function PluginRatings({ slug, name }: { slug: string; name?: string }) {
  const { t, i18n } = useTranslation();
  const titleId = useId();
  const state = useRatingState(slug);
  const [editor, setEditor] = useState({
    open: false,
    draft: NO_DRAFT,
    error: null as string | null,
  });
  const [reviewsOpen, setReviewsOpen] = useState(false);
  const { save, remove } = useRateMutations(slug, (error, draft) => {
    const message = communityErrorText(error, t, i18n.language);
    // A refused rating comes back into the editor, with why.
    if (draft) setEditor({ open: true, draft, error: message });
    else showToast({ title: message, tone: 'error' });
  });
  const openEditor = (stars: number) => {
    const mine = state.data?.mine;
    setEditor({
      open: true,
      draft: { stars, text: mine?.text ?? '' },
      error: null,
    });
  };

  let body: ReactNode;
  if (state.isPending) {
    body = (
      <div className={styles.status}>
        <Spinner size="small" label={t('storeCommunity.ratings.loading')} />
      </div>
    );
  } else if (state.isError) {
    body = (
      <div className={styles.status}>
        <p className={styles.statusText}>{communityErrorText(state.error, t, i18n.language)}</p>
        {!isClosedError(state.error) && (
          <Button size="small" onPress={() => void state.refetch()}>
            {t('common.retry')}
          </Button>
        )}
      </div>
    );
  } else {
    const { rating } = state.data;
    const average = rating.average === null ? null : rating.average.toFixed(1);
    body = (
      <>
        <div className={styles.summary}>
          <div className={styles.big}>
            <span className={styles.average}>
              <span aria-hidden="true">{average ?? '–'}</span>
              <span className="visually-hidden">
                {average === null
                  ? t('storeCommunity.ratings.none')
                  : t('storeCommunity.ratings.averageLabel', { average })}
              </span>
            </span>
            <span className={styles.outOf}>{t('storeCommunity.ratings.outOf')}</span>
          </div>
          <Distribution state={state.data} />
        </div>
        <div className={styles.foot}>
          <span className={styles.count}>
            {rating.count > 0
              ? t('storeCommunity.ratings.count', { count: rating.count })
              : t('storeCommunity.ratings.none')}
          </span>
          <MyRating state={state.data} onRate={openEditor} />
        </div>
        {rating.count > 0 && (
          <AriaButton className={styles.link} onPress={() => setReviewsOpen(true)}>
            {t('storeCommunity.reviews.open')}
            <ChevronRight aria-hidden="true" />
          </AriaButton>
        )}
      </>
    );
  }

  return (
    <section className={styles.block} aria-labelledby={titleId}>
      <h2 id={titleId} className={styles.title}>
        {t('storeCommunity.ratings.title')}
      </h2>
      <div className={styles.pane}>{body}</div>
      <RatingEditor
        name={name}
        mine={state.data?.mine ?? null}
        initial={editor.draft}
        error={editor.error}
        isOpen={editor.open}
        onOpenChange={(open) => setEditor((current) => ({ ...current, open }))}
        onSave={(draft) => save.mutate(draft)}
        onRemove={() => remove.mutate()}
      />
      <ReviewsSheet
        slug={slug}
        title={t('storeCommunity.reviews.title')}
        isOpen={reviewsOpen}
        onOpenChange={setReviewsOpen}
        onEditMine={() => openEditor(state.data?.mine?.stars ?? 0)}
      />
    </section>
  );
}
