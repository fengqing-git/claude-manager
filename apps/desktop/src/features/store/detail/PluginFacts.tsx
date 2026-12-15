import {
  Database,
  Gauge,
  type LucideIcon,
  MessagesSquare,
  Palette,
  Route,
  SquareTerminal,
  Users,
  Zap,
} from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { DEVELOPER_ICONS, KIND_ICONS } from '../badges';
import { useRatingState } from '../community/useRatings';
import { Stars } from '../parts/Stars';
import { useStoreFormat } from '../parts/useStoreFormat';
import type { StoreCategory, StorePluginPage } from '../types';
import styles from './PluginFacts.module.css';

export const CATEGORY_ICONS: Record<StoreCategory, LucideIcon> = {
  productivity: Zap,
  chat: MessagesSquare,
  accounts: Gauge,
  network: Route,
  'developer-tools': SquareTerminal,
  data: Database,
  appearance: Palette,
  collaboration: Users,
};

interface FactProps {
  label: ReactNode;
  value: ReactNode;
  unit?: string;
  sub: ReactNode;
  /** Read in place of the figure, when the figure alone says too little. */
  spoken?: string;
}

function Fact({ label, value, unit, sub, spoken }: FactProps) {
  return (
    <div className={styles.fact}>
      <dt className={styles.label}>{label}</dt>
      <dd className={styles.value}>
        <span aria-hidden={spoken ? true : undefined} className={styles.figure}>
          {value}
          {unit && <span className={styles.unit}>{unit}</span>}
        </span>
        {spoken && <span className="visually-hidden">{spoken}</span>}
      </dd>
      <dd className={styles.sub}>{sub}</dd>
    </div>
  );
}

/** The row of facts under a plugin's head: one figure each, as on the App Store. */
export function PluginFacts({ page }: { page: StorePluginPage }) {
  const { t } = useTranslation();
  const format = useStoreFormat();
  const { installs, kind, publisher, size, version, publishedAt } = page;
  // The ratings card's figures once read, so a rating just given counts here too.
  const rating = useRatingState(page.slug).data?.rating ?? page.rating;
  const category = page.categories[0];
  const KindIcon = KIND_ICONS[kind];
  const TierIcon = DEVELOPER_ICONS[publisher.tier];
  const CategoryIcon = category ? CATEGORY_ICONS[category] : null;
  const installed = format.countParts(installs);
  const bytes = format.sizeParts(size);
  return (
    <dl className={styles.facts}>
      {rating.average === null ? (
        <Fact label={t('store.facts.ratings')} value="–" sub={t('store.rating.none')} />
      ) : (
        <Fact
          label={t('store.facts.ratingCount', { count: rating.count })}
          value={format.average(rating.average)}
          spoken={t('store.rating.summary', {
            average: format.average(rating.average),
            count: rating.count,
          })}
          sub={<Stars value={rating.average} size="tiny" />}
        />
      )}
      <Fact
        label={t('store.facts.installs')}
        value={installed.value}
        unit={installed.unit}
        sub={t('store.facts.installsSub')}
      />
      <Fact
        label={t('store.facts.kind')}
        value={<KindIcon aria-hidden="true" />}
        sub={t(`store.badge.kind.${kind}`)}
      />
      {category && CategoryIcon && (
        <Fact
          label={t('store.facts.category')}
          value={<CategoryIcon aria-hidden="true" />}
          sub={t(`store.categories.${category}`)}
        />
      )}
      <Fact
        label={t('store.facts.developer')}
        value={<TierIcon aria-hidden="true" />}
        sub={t(`store.badge.tier.${publisher.tier}`)}
      />
      <Fact label={t('store.facts.size')} value={bytes.value} sub={bytes.unit} />
      <Fact label={t('store.facts.version')} value={version} sub={format.day(publishedAt)} />
    </dl>
  );
}
