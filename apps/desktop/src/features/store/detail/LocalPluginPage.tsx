import { Info } from 'lucide-react';
import { useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { usePluginOpener } from '@/features/plugins/frame/openPlugin';
import { EndsSessionDialog } from '@/features/plugins/installed';
import { useIsStoreClosed } from '@/features/plugins/useIsStoreClosed';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { apiError, toApiError } from '@/ipc/errors';
import { Button } from '@/ui/Button';
import { PageLayout } from '@/ui/PageLayout';
import { Spinner } from '@/ui/Spinner';
import { AbilityList } from '../parts/AbilityList';
import type { usePluginActions } from '../parts/usePluginActions';
import type { InstalledPlugin } from '../types';
import { Block } from './Block';
import { DetailHeader } from './DetailHeader';
import styles from './LocalPluginPage.module.css';
import { PageAction } from './PageAction';
import { type HeroPlugin, PluginHero } from './PluginHero';
import { useScrolledPast } from './usePageScroll';

export interface LocalPluginPageProps {
  installed: InstalledPlugin;
  /** Why the store's page isn't here; none while the store isn't open, or not known to be yet. */
  error: unknown;
  onRetry: () => void;
  backHref: string;
  actions: ReturnType<typeof usePluginActions>;
}

function heroOf(plugin: InstalledPlugin): HeroPlugin {
  return {
    id: plugin.id,
    slug: plugin.slug,
    name: plugin.name,
    summary: '',
    icon: null,
    kind: plugin.kind,
    maintenance: false,
    maintenanceNote: null,
    support: 'supported',
    minApp: '',
    publisher: { id: '', name: plugin.publisher ?? '', tier: plugin.tier },
  };
}

/**
 * An installed plugin's page from what this computer knows, while the store is closed to this
 * member or out of reach: who made it, what it may do, and whether Claude Manager stopped it.
 */
export function LocalPluginPage({
  installed,
  error,
  onRetry,
  backHref,
  actions,
}: LocalPluginPageProps) {
  const { t } = useTranslation();
  const nameRef = useRef<HTMLHeadingElement>(null);
  const isScrolled = useScrolledPast(nameRef, true);
  const hero = heroOf(installed);
  const isClosed = useIsStoreClosed();
  const closed = isClosed ? apiError('store_closed', 'the store is closed') : null;
  const problem = error ? toApiError(error) : closed;
  const note = problem ? describeError(problem, currentLanguage()).title : t('common.loading');
  const state = actions.stateOf(hero);
  const progress = actions.progressOf(hero);
  const open = usePluginOpener(installed);
  const handlers = {
    onGet: () => {},
    onUpdate: () => actions.update(hero),
    onStop: () => actions.stop(hero),
  };
  return (
    <PageLayout
      header={
        <DetailHeader
          plugin={hero}
          installedIcon={installed.id}
          isScrolled={isScrolled}
          backHref={backHref}
          action={
            <PageAction
              size="regular"
              state={state}
              name={hero.name}
              progress={progress}
              onOpen={open}
              {...handlers}
            />
          }
        />
      }
    >
      <div className={styles.page}>
        <PluginHero
          plugin={hero}
          state={state}
          progress={progress}
          subline={t('store.install.version', { version: installed.version })}
          block={installed.blocked}
          installedIcon={installed.id}
          onOpen={open}
          nameRef={nameRef}
          {...handlers}
        />
        <p className={styles.note}>
          {problem ? <Info aria-hidden="true" /> : <Spinner size="small" />}
          <span>{note}</span>
          {problem?.code === 'server_unreachable' && (
            <Button size="small" onPress={onRetry}>
              {t('common.retry')}
            </Button>
          )}
        </p>
        <Block title={t('store.page.abilities')}>
          <AbilityList abilities={installed.abilities} variant="page" />
        </Block>
      </div>
      <EndsSessionDialog {...actions.updateDialog} />
    </PageLayout>
  );
}
