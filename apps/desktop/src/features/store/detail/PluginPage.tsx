import { useNavigate, useParams, useRouter } from '@tanstack/react-router';
import { useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { usePluginOpener } from '@/features/plugins/frame/openPlugin';
import { EndsSessionDialog } from '@/features/plugins/installed';
import { useIsStoreClosed } from '@/features/plugins/useIsStoreClosed';
import { apiError } from '@/ipc/errors';
import { PageLayout } from '@/ui/PageLayout';
import { PluginCommunity, PluginRatings } from '../community';
import { useInstallProgressFeed } from '../data/installProgress';
import { useListedPlugin, usePluginPage } from '../data/usePluginPage';
import { useStoreStatus } from '../data/useStoreStatus';
import { InstallSheet } from '../install/InstallSheet';
import { AbilityList } from '../parts/AbilityList';
import { usePluginActions } from '../parts/usePluginActions';
import { StoreGate } from '../StoreGate';
import { lastStoreSearch } from '../storeSearch';
import { AboutBlock } from './AboutBlock';
import { Block } from './Block';
import { DetailHeader } from './DetailHeader';
import { DeveloperPane } from './DeveloperPane';
import { LocalPluginPage } from './LocalPluginPage';
import { PageAction } from './PageAction';
import { PageProblem } from './PageProblem';
import { PluginFacts } from './PluginFacts';
import { PluginHero } from './PluginHero';
import styles from './PluginPage.module.css';
import { ScreenshotStrip } from './ScreenshotStrip';
import { useFitsInView, useScrolledPast } from './usePageScroll';
import { VersionPane } from './VersionPane';

function PageSkeleton() {
  const { t } = useTranslation();
  return (
    <div className={styles.skeleton} role="status">
      <span className={styles.skeletonFacts} />
      <span className={styles.skeletonShots}>
        <span />
        <span />
        <span />
      </span>
      <span className={styles.skeletonLine} />
      <span className={styles.skeletonLine} data-short />
      <span className="visually-hidden">{t('store.page.loading')}</span>
    </div>
  );
}

const CLOSED = apiError('store_closed', 'the store is closed');

function PluginPageContent({ slug }: { slug: string }) {
  const { t } = useTranslation();
  const router = useRouter();
  const navigate = useNavigate();
  const status = useStoreStatus();
  const isClosed = useIsStoreClosed();
  const query = usePluginPage(slug, status.open);
  const listed = useListedPlugin(slug);
  const actions = usePluginActions();
  const local = actions.installed.find(slug);
  useInstallProgressFeed();
  const nameRef = useRef<HTMLHeadingElement>(null);
  const developerRef = useRef<HTMLHeadingElement>(null);
  const sideRef = useRef<HTMLElement>(null);
  const page = query.data;
  const plugin = page ?? listed;
  const isScrolled = useScrolledPast(nameRef, plugin !== undefined);
  const sideFits = useFitsInView(sideRef, page !== undefined);

  const backSearch = lastStoreSearch();
  const backHref = router.buildLocation({ to: '/store', search: backSearch }).href;
  const goBack = () => void navigate({ to: '/store', search: backSearch });

  const state = plugin ? actions.stateOf(plugin) : 'get';
  const progress = plugin ? actions.progressOf(plugin) : undefined;
  const handlers = plugin
    ? {
        onGet: () => actions.get(plugin),
        onUpdate: () => actions.update(plugin),
        onStop: () => actions.stop(plugin),
      }
    : { onGet: () => {}, onUpdate: () => {}, onStop: () => {} };
  const installed = plugin ? actions.installed.find(plugin.slug, plugin.id) : undefined;
  const open = usePluginOpener(installed);
  const subline =
    state === 'update' && installed?.update
      ? t('store.page.newVersion', { version: installed.update.version })
      : state === 'get' && actions.installed.autoUpdate
        ? t('store.page.autoUpdate')
        : undefined;

  const showDeveloper = () => {
    const heading = developerRef.current;
    if (!heading) return;
    heading.scrollIntoView({ behavior: 'smooth', block: 'start' });
    heading.focus({ preventScroll: true });
  };

  const isNotOpen = status.isKnown && !status.open;
  // Closed, not known to be open yet or out of reach, an installed plugin still shows what this
  // computer knows.
  if (local && !page && (isNotOpen || query.isError)) {
    return (
      <LocalPluginPage
        installed={local}
        error={isNotOpen ? status.refusal : query.error}
        onRetry={() => void query.refetch()}
        backHref={backHref}
        actions={actions}
      />
    );
  }

  const failure = query.isError && !page ? query.error : null;
  const problem = isClosed ? CLOSED : (status.refusal ?? failure);
  if (problem && (!isClosed || actions.installed.isLoaded)) {
    return (
      <PageLayout
        header={
          <DetailHeader plugin={undefined} isScrolled={false} backHref={backHref} action={null} />
        }
      >
        <h1 className="visually-hidden" tabIndex={-1} data-page-title>
          {listed?.name ?? t('store.title')}
        </h1>
        <PageProblem error={problem} onRetry={() => void query.refetch()} onBack={goBack} />
      </PageLayout>
    );
  }

  return (
    <PageLayout
      header={
        <DetailHeader
          plugin={plugin}
          isScrolled={isScrolled}
          backHref={backHref}
          action={
            plugin && (
              <PageAction
                size="regular"
                state={state}
                name={plugin.name}
                progress={progress}
                onOpen={open}
                {...handlers}
              />
            )
          }
        />
      }
    >
      <div className={styles.page}>
        <PluginHero
          plugin={plugin}
          state={state}
          progress={progress}
          subline={subline}
          block={installed?.blocked}
          onOpen={open}
          onDeveloper={showDeveloper}
          nameRef={nameRef}
          {...handlers}
        />
        {page ? (
          <>
            <PluginFacts page={page} />
            {page.screenshots.length > 0 && (
              <ScreenshotStrip paths={page.screenshots} captions={page.captions} name={page.name} />
            )}
            <div className={styles.body}>
              <div className={styles.main}>
                {page.description?.trim() && <AboutBlock page={page} />}
                <Block title={t('store.page.abilities')}>
                  <AbilityList abilities={page.abilities} variant="page" />
                </Block>
              </div>
              <aside
                ref={sideRef}
                className={styles.side}
                data-sticky={sideFits || undefined}
                aria-label={t('store.page.side')}
              >
                <PluginRatings slug={page.slug} name={page.name} />
                <VersionPane page={page} />
                <DeveloperPane page={page} headingRef={developerRef} />
              </aside>
              <div className={styles.community}>
                {/* With none yet, the empty state says so: a 0 beside the title would repeat it. */}
                <PluginCommunity
                  slug={page.slug}
                  count={page.comments > 0 ? page.comments : undefined}
                />
              </div>
            </div>
          </>
        ) : (
          <PageSkeleton />
        )}
      </div>
      {actions.panel && (
        <InstallSheet
          slug={actions.panel.slug}
          name={actions.panel.name}
          icon={actions.panel.icon}
          isOpen
          onOpenChange={(isOpen) => {
            if (!isOpen) actions.closePanel();
          }}
        />
      )}
      <EndsSessionDialog {...actions.updateDialog} />
    </PageLayout>
  );
}

/** A plugin's page in the store: what it is, what it does, and one button to have it. */
export function PluginPage() {
  const params = useParams({ strict: false }) as { slug?: string };
  const slug = params.slug ?? '';
  return (
    <StoreGate>
      <PluginPageContent key={slug} slug={slug} />
    </StoreGate>
  );
}
