import { Copy, RotateCw } from 'lucide-react';
import { useLayoutEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { Clipped } from '@/features/store/community/Clipped';
import { toLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { useHost } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import type { InstalledPlugin, PluginLogLine } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { InlineError } from '@/ui/InlineError';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { Spinner } from '@/ui/Spinner';
import { showToast } from '@/ui/Toast';
import styles from './LogsSheet.module.css';
import { usePluginLogs } from './usePlugins';

function clock(at: string, locale: string): string {
  return new Date(at).toLocaleTimeString(locale, { hour12: false });
}

function asText(lines: readonly PluginLogLine[]): string {
  return lines.map((line) => `${line.at} ${line.level.toUpperCase()} ${line.message}`).join('\n');
}

/** The latest lines the plugin wrote, oldest first, as plain text. */
export function LogsSheet({ plugin, ...props }: ModalProps & { plugin: InstalledPlugin }) {
  const { t, i18n } = useTranslation();
  const host = useHost();
  const logs = usePluginLogs(plugin.id, props.isOpen);
  const scroller = useRef<HTMLPreElement>(null);
  const lines = logs.data ?? [];

  // Opens on the newest lines, where a problem usually is.
  useLayoutEffect(() => {
    const element = scroller.current;
    if (element && lines.length > 0) element.scrollTop = element.scrollHeight;
  }, [lines]);

  return (
    <Sheet
      {...props}
      size="large"
      title={<Clipped>{t('plugins.logs.title', { name: plugin.name })}</Clipped>}
      footer={(close) => (
        <>
          <Button
            icon={<RotateCw />}
            className={styles.refresh}
            isPending={logs.isFetching}
            onPress={() => void logs.refetch()}
          >
            {t('plugins.logs.refresh')}
          </Button>
          <Button
            icon={<Copy />}
            isDisabled={lines.length === 0}
            onPress={async () => {
              await host.copyText(asText(lines));
              showToast({ title: t('plugins.logs.copied'), tone: 'success' });
            }}
          >
            {t('plugins.logs.copyAll')}
          </Button>
          <Button variant="primary" onPress={close}>
            {t('common.done')}
          </Button>
        </>
      )}
    >
      {logs.isError ? (
        <InlineError
          title={t('plugins.logs.failed')}
          hint={describeError(toApiError(logs.error), toLanguage(i18n.language)).title}
        />
      ) : logs.isPending ? (
        <div className={styles.loading}>
          <Spinner label={t('plugins.logs.loading')} />
        </div>
      ) : (
        <pre
          ref={scroller}
          className={styles.log}
          role="log"
          aria-live="off"
          aria-label={t('plugins.logs.label')}
          // biome-ignore lint/a11y/noNoninteractiveTabindex: the scrollable log must be reachable by keyboard
          tabIndex={0}
        >
          {lines.length === 0
            ? t('plugins.logs.empty')
            : lines.map((line, index) => (
                // biome-ignore lint/suspicious/noArrayIndexKey: log lines can repeat; their position is their identity
                <span key={index} className={styles.line} data-level={line.level}>
                  <span className={styles.time}>{clock(line.at, i18n.language)}</span>
                  <span className={styles.level}>{line.level.toUpperCase()}</span>
                  {line.message}
                  {'\n'}
                </span>
              ))}
        </pre>
      )}
    </Sheet>
  );
}
