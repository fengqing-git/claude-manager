import { type Ref, useId } from 'react';
import { Link } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { DeveloperBadge } from '../badges';
import { isPaused, type PausedState, PauseNote } from '../parts/PauseNote';
import { PluginIcon } from '../parts/PluginIcon';
import type { OfferState, PluginBlock, StoreListing } from '../types';
import { PageAction } from './PageAction';
import styles from './PluginHero.module.css';

/** What a plugin's head needs, which the list already had before its page arrives. */
export type HeroPlugin = Pick<
  StoreListing,
  | 'id'
  | 'slug'
  | 'name'
  | 'summary'
  | 'icon'
  | 'kind'
  | 'maintenance'
  | 'maintenanceNote'
  | 'support'
  | 'minApp'
> & { publisher: StoreListing['publisher'] };

export interface PluginHeroProps {
  /** Absent while a page opened by its address is on its way. */
  plugin: HeroPlugin | undefined;
  state: OfferState;
  progress?: number;
  /** Under the button, such as 「自動更新」. */
  subline?: string;
  /** Claude Manager stopped the copy installed here, and why. */
  block?: PluginBlock | null;
  /** The installed plugin whose own icon stands in when the store's can't be had. */
  installedIcon?: string;
  onGet: () => void;
  onUpdate: () => void;
  onStop: () => void;
  /** Opens the installed plugin's own page; without it there is no 「開啟」. */
  onOpen?: () => void;
  /** Leads to the developer's details; without it the name is plain text. */
  onDeveloper?: () => void;
  nameRef?: Ref<HTMLHeadingElement>;
}

/** A plugin's head: its icon, name, maker and one-line summary beside its one strong button. */
export function PluginHero({
  plugin,
  state,
  progress,
  subline,
  block,
  installedIcon,
  onGet,
  onUpdate,
  onStop,
  onOpen,
  onDeveloper,
  nameRef,
}: PluginHeroProps) {
  const { t } = useTranslation();
  const noteId = useId();
  // The publisher's word on the maintenance shows even where the plugin is installed.
  const paused: PausedState | null = block
    ? 'blocked'
    : isPaused(state)
      ? state
      : plugin?.maintenance && plugin.maintenanceNote
        ? 'maintenance'
        : null;
  return (
    <section className={styles.hero} aria-label={plugin?.name}>
      {plugin ? (
        <PluginIcon
          path={plugin.icon}
          installed={installedIcon}
          name={plugin.name}
          slug={plugin.slug}
          size={96}
          isMuted={block ? true : undefined}
          className={styles.icon}
        />
      ) : (
        <span className={styles.iconPlaceholder} aria-hidden="true" />
      )}
      <div className={styles.titles}>
        <h1 ref={nameRef} className={styles.name} tabIndex={-1} data-page-title>
          {plugin ? (
            plugin.name
          ) : (
            <>
              <span className={styles.namePlaceholder} aria-hidden="true" />
              <span className="visually-hidden">{t('store.page.loading')}</span>
            </>
          )}
        </h1>
        {plugin ? (
          <>
            <div className={styles.developer}>
              {onDeveloper ? (
                <Link className={styles.developerName} onPress={onDeveloper}>
                  {plugin.publisher.name}
                </Link>
              ) : (
                plugin.publisher.name && (
                  <span className={styles.developerText}>{plugin.publisher.name}</span>
                )
              )}
              <DeveloperBadge tier={plugin.publisher.tier} size="medium" isTabbable isDetailed />
            </div>
            {plugin.summary && <p className={styles.summary}>{plugin.summary}</p>}
            {paused && (
              <PauseNote
                id={noteId}
                state={paused}
                minApp={plugin.minApp}
                reason={block?.reason}
                publisherNote={plugin.maintenanceNote}
                isFull
                className={styles.note}
              />
            )}
          </>
        ) : (
          <span className={styles.linePlaceholder} aria-hidden="true" />
        )}
      </div>
      {plugin && (
        <div className={styles.cta} data-open={onOpen ? true : undefined}>
          <PageAction
            size="large"
            state={state}
            name={plugin.name}
            progress={progress}
            onGet={onGet}
            onUpdate={onUpdate}
            onStop={onStop}
            onOpen={onOpen}
            describedBy={paused ? noteId : undefined}
          />
          {subline && <span className={styles.subline}>{subline}</span>}
        </div>
      )}
    </section>
  );
}
