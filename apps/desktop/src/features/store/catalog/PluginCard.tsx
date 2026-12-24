import { Download } from 'lucide-react';
import { useId, useRef } from 'react';
import { Link } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useNoteFocus } from '@/features/plugins/installed';
import { DeveloperBadge, KindTag } from '../badges';
import { GetButton } from '../parts/GetButton';
import { isPaused, type PausedState, PauseNote } from '../parts/PauseNote';
import { PluginIcon } from '../parts/PluginIcon';
import { Stars } from '../parts/Stars';
import { useNameIsCut } from '../parts/useNameIsCut';
import { useStoreFormat } from '../parts/useStoreFormat';
import type { OfferState, PluginBlock, StoreListing } from '../types';
import styles from './PluginCard.module.css';

export interface PluginCardProps {
  item: StoreListing;
  state: OfferState;
  progress?: number;
  /** Claude Manager stopped the copy installed here, and why. */
  block?: PluginBlock | null;
  onGet: (item: StoreListing) => void;
  onUpdate: (item: StoreListing) => void;
  onStop: (item: StoreListing) => void;
}

/** Rating, installs and size, in the quiet line at a card's foot. */
export function ListingFacts({ item }: { item: StoreListing }) {
  const { t } = useTranslation();
  const format = useStoreFormat();
  const { average, count } = item.rating;
  return (
    <span className={styles.facts}>
      {average === null ? (
        <span>{t('store.rating.none')}</span>
      ) : (
        <>
          <Stars value={average} size="tiny" />
          <span aria-hidden="true">
            <span className={styles.average}>{format.average(average)}</span> (
            {format.number(count)})
          </span>
          <span className="visually-hidden">
            {t('store.rating.summary', { average: format.average(average), count })}
          </span>
        </>
      )}
      <span className={styles.dot} aria-hidden="true" />
      <span className={styles.installs}>
        <Download aria-hidden="true" />
        <span aria-hidden="true">{format.count(item.installs)}</span>
        <span className="visually-hidden">
          {t('store.meta.installs', { count: item.installs, shown: format.count(item.installs) })}
        </span>
      </span>
      <span className={styles.dot} aria-hidden="true" />
      <span>{format.bytes(item.size)}</span>
    </span>
  );
}

/**
 * One plugin in the list. The name leads to its page and the whole card answers the pointer;
 * the button gets it, and the developer's identity sits right under the name. The name also
 * takes the keyboard from a button that is gone once its update is in.
 */
export function PluginCard({
  item,
  state,
  progress,
  block,
  onGet,
  onUpdate,
  onStop,
}: PluginCardProps) {
  const noteId = useId();
  const line = useRef<HTMLDivElement>(null);
  const developer = useRef<HTMLSpanElement>(null);
  const isCut = useNameIsCut(line, developer, item.publisher.name);
  const link = useRef<HTMLAnchorElement>(null);
  const focus = useNoteFocus(link);
  const pause: PausedState | null =
    progress !== undefined ? null : block ? 'blocked' : isPaused(state) ? state : null;
  const paused = pause !== null;
  // The publisher's word on the maintenance takes the summary's place, even where it's installed.
  const note: PausedState | null =
    pause ?? (progress === undefined && item.maintenanceNote ? 'maintenance' : null);
  return (
    <article className={styles.card} data-paused={paused || undefined}>
      <div className={styles.top} {...focus}>
        <PluginIcon
          path={item.icon}
          name={item.name}
          slug={item.slug}
          size={56}
          isMuted={paused}
          className={styles.icon}
        />
        <h3 className={styles.name}>
          <Link ref={link} href={`/store/${encodeURIComponent(item.slug)}`} className={styles.link}>
            {item.name}
          </Link>
        </h3>
        <GetButton
          state={state}
          name={item.name}
          progress={progress}
          onGet={() => onGet(item)}
          onUpdate={() => onUpdate(item)}
          onStop={() => onStop(item)}
          describedBy={note ? noteId : undefined}
          className={styles.action}
        />
        <div ref={line} className={styles.by}>
          <DeveloperBadge tier={item.publisher.tier} className={styles.lifted} />
          <span ref={developer} className={styles.developer}>
            {item.publisher.name}
          </span>
          <KindTag kind={item.kind} isCompact={isCut} className={styles.kind} />
        </div>
      </div>
      {note ? (
        <PauseNote
          id={noteId}
          state={note}
          minApp={item.minApp}
          reason={block?.reason}
          publisherNote={item.maintenanceNote}
          className={styles.body}
        />
      ) : (
        <p className={styles.summary}>{item.summary}</p>
      )}
      <div className={styles.foot}>
        <ListingFacts item={item} />
      </div>
    </article>
  );
}
