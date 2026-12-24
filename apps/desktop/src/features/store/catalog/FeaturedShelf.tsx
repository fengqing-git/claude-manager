import { Gem, type LucideIcon, ShieldCheck, TrendingUp } from 'lucide-react';
import { useId, useRef } from 'react';
import { Link } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useNoteFocus } from '@/features/plugins/installed';
import { DeveloperBadge } from '../badges';
import { GetButton } from '../parts/GetButton';
import { PluginIcon } from '../parts/PluginIcon';
import type { DeveloperTier, OfferState, StoreListing } from '../types';
import styles from './FeaturedShelf.module.css';

/** The shelf shows a row of three; the rest of the featured stay in the list below. */
const SHOWN = 3;

const EYEBROW_ICONS: Record<DeveloperTier, LucideIcon> = {
  official: ShieldCheck,
  partner: Gem,
  regular: TrendingUp,
};

const HUES = ['teal', 'purple', 'orange', 'blue', 'pink', 'green'] as const;

function FeaturedCard({
  item,
  hue,
  state,
  progress,
  onGet,
  onUpdate,
  onStop,
}: {
  item: StoreListing;
  hue: (typeof HUES)[number];
  state: OfferState;
  progress?: number;
  onGet: () => void;
  onUpdate: () => void;
  onStop: () => void;
}) {
  const { t } = useTranslation();
  const Eyebrow = EYEBROW_ICONS[item.publisher.tier];
  const link = useRef<HTMLAnchorElement>(null);
  const focus = useNoteFocus(link);
  return (
    <article className={styles.hero} data-hue={hue}>
      <div className={styles.text}>
        <p className={styles.eyebrow}>
          <Eyebrow aria-hidden="true" />
          {t(`store.featured.eyebrow.${item.publisher.tier}`)}
        </p>
        <h3 className={styles.title}>
          <Link ref={link} href={`/store/${encodeURIComponent(item.slug)}`} className={styles.link}>
            {item.name}
          </Link>
        </h3>
        <p className={styles.pitch}>{item.summary}</p>
      </div>
      <div className={styles.art} aria-hidden="true">
        <span className={styles.halo} />
        <span className={styles.ring} data-ring="inner" />
        <span className={styles.ring} data-ring="outer" />
        <PluginIcon path={item.icon} name={item.name} slug={item.slug} size={48} />
      </div>
      <div className={styles.foot} {...focus}>
        <DeveloperBadge tier={item.publisher.tier} className={styles.lifted} />
        <span className={styles.developer}>{item.publisher.name}</span>
        <GetButton
          state={state}
          name={item.name}
          progress={progress}
          onGet={onGet}
          onUpdate={onUpdate}
          onStop={onStop}
          className={styles.action}
        />
      </div>
    </article>
  );
}

export interface FeaturedShelfProps {
  items: readonly StoreListing[];
  stateOf: (item: StoreListing) => OfferState;
  progressOf: (item: StoreListing) => number | undefined;
  onGet: (item: StoreListing) => void;
  onUpdate: (item: StoreListing) => void;
  onStop: (item: StoreListing) => void;
}

/** 精選: the store's own picks, larger, each on a wash of its own colour. */
export function FeaturedShelf({
  items,
  stateOf,
  progressOf,
  onGet,
  onUpdate,
  onStop,
}: FeaturedShelfProps) {
  const { t } = useTranslation();
  const titleId = useId();
  if (items.length === 0) return null;
  return (
    <section className={styles.section} aria-labelledby={titleId}>
      <div className={styles.header}>
        <h2 id={titleId} className={styles.heading}>
          {t('store.featured.title')}
        </h2>
      </div>
      <ul className={styles.shelf}>
        {items.slice(0, SHOWN).map((item, index) => (
          <li key={item.slug} className={styles.slot}>
            <FeaturedCard
              item={item}
              hue={HUES[index % HUES.length] ?? 'blue'}
              state={stateOf(item)}
              progress={progressOf(item)}
              onGet={() => onGet(item)}
              onUpdate={() => onUpdate(item)}
              onStop={() => onStop(item)}
            />
          </li>
        ))}
      </ul>
    </section>
  );
}
