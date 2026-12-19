import { type ErrorComponentProps, useRouter } from '@tanstack/react-router';
import { LucideProvider, RotateCw, TriangleAlert } from 'lucide-react';
import { useEffect, useId, useRef, useState } from 'react';
import { I18nProvider } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { ariaLocale, currentLanguage } from '@/i18n';
import { useHost } from '@/ipc/DaemonProvider';
import { isWindows } from '@/lib/platform';
import { componentStackOf, currentRoute, errorDetail } from '@/lib/renderErrors';
import { Button } from '@/ui/Button';
import { CopyButton } from '@/ui/CopyButton';
import { Disclosure } from '@/ui/Disclosure';
import styles from './AppErrorPage.module.css';
import { PageTrafficLights } from './TrafficLights';
import { WindowControls } from './WindowControls';

/** Loads the window's page again from the start; tests listen in here. */
export const windowReload = { run: () => window.location.reload() };

/** Where, what and from which components, for the details and for copying. */
function errorReport(error: unknown, appVersion: string): string {
  const components = componentStackOf(error);
  return [
    `Claude Manager ${appVersion} · ${currentRoute()}`,
    errorDetail(error),
    components && `components:\n${components}`,
  ]
    .filter(Boolean)
    .join('\n\n');
}

function ErrorContent({
  error,
  reset,
  isWholeWindow,
}: ErrorComponentProps & { isWholeWindow: boolean }) {
  const { t } = useTranslation();
  const router = useRouter();
  const host = useHost();
  const title = useRef<HTMLHeadingElement>(null);
  const reloadNote = useId();
  const [report, setReport] = useState(() => errorReport(error, host.appVersion));
  // React names the components the error came from once this has been drawn.
  useEffect(() => setReport(errorReport(error, host.appVersion)), [error, host.appVersion]);
  // Focus that went down with what failed comes to the title, which screen readers then say.
  useEffect(() => {
    const frame = requestAnimationFrame(() => {
      const focused = document.activeElement;
      if (!focused || focused === document.body || !focused.isConnected) {
        title.current?.focus({ preventScroll: true });
      }
    });
    return () => cancelAnimationFrame(frame);
  }, []);
  const retry = () => {
    reset();
    void router.invalidate();
  };
  return (
    <div className={styles.content}>
      <div className={styles.icon} aria-hidden="true">
        <TriangleAlert />
      </div>
      <h1 ref={title} className={styles.title} tabIndex={-1} data-page-title>
        {t(isWholeWindow ? 'renderError.windowTitle' : 'renderError.pageTitle')}
      </h1>
      <p className={styles.description}>
        {t(isWholeWindow ? 'renderError.windowBody' : 'renderError.pageBody')}
      </p>
      {/* Terminals go on behind what failed, the whole window's too: trying again keeps them. */}
      <div className={styles.actions}>
        <Button variant="primary" onPress={retry}>
          {t('renderError.retry')}
        </Button>
        <Button
          icon={<RotateCw />}
          aria-describedby={reloadNote}
          onPress={() => windowReload.run()}
        >
          {t('renderError.reload')}
        </Button>
        <CopyButton
          variant="plain"
          showLabel
          label={t('renderError.copy')}
          onCopy={() => host.copyText(errorReport(error, host.appVersion))}
        />
      </div>
      <p id={reloadNote} className={styles.note}>
        {t('renderError.reloadEndsTerminals')}
      </p>
      <Disclosure title={t('renderError.details')} level={2} className={styles.details}>
        <pre className={styles.report}>{report}</pre>
      </Disclosure>
    </div>
  );
}

/**
 * A page that failed to draw, in the page's place: the sidebar and the window buttons stay, and
 * the line along the top still drags the window, as a page header's does.
 */
export function AppErrorPage(props: ErrorComponentProps) {
  return (
    <div className={styles.page}>
      <div className={styles.dragStrip} data-tauri-drag-region />
      <div className={styles.stage}>
        <ErrorContent {...props} isWholeWindow={false} />
      </div>
    </div>
  );
}

/**
 * The whole window, when what holds every page failed. Only what the app itself provides is
 * left, so it brings its own locale, icons and title bar, and on Windows its window buttons.
 */
export function AppErrorWindow(props: ErrorComponentProps) {
  // Follows the language, which the locale below is read from.
  useTranslation();
  return (
    <I18nProvider locale={ariaLocale(currentLanguage())}>
      <LucideProvider strokeWidth={1.75} size={16}>
        <div className={styles.window}>
          <PageTrafficLights />
          <div className={styles.titleBar} data-tauri-drag-region />
          <main id="main" className={styles.stage}>
            <ErrorContent {...props} isWholeWindow />
          </main>
          {isWindows() && <WindowControls />}
        </div>
      </LucideProvider>
    </I18nProvider>
  );
}
