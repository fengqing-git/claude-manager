import { Copy, FolderSearch } from 'lucide-react';
import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useDaemon, useHost } from '@/ipc/DaemonProvider';
import { useSystemStatus } from '@/ipc/queries';
import { isWindows } from '@/lib/platform';
import { Button } from '@/ui/Button';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { Switch } from '@/ui/Switch';
import { showToast } from '@/ui/Toast';
import styles from './LogViewerSheet.module.css';

const MAX_LINES = 2000;

function levelOf(line: string): 'error' | 'warn' | 'info' {
  if (/\bERROR\b/.test(line)) return 'error';
  if (/\bWARN\b/.test(line)) return 'warn';
  return 'info';
}

/** The daemon's log, following new lines while the person stays at the bottom. */
export function LogViewerSheet(props: ModalProps) {
  const { t } = useTranslation();
  const client = useDaemon();
  const host = useHost();
  const logDir = useSystemStatus().data?.logDir;
  const [lines, setLines] = useState<string[]>([]);
  const [follow, setFollow] = useState(true);
  const scroller = useRef<HTMLPreElement>(null);

  useEffect(() => {
    const tail = client.tailLogs({ lines: 500, follow: true }, (line) =>
      setLines((current) => [...current.slice(-(MAX_LINES - 1)), line]),
    );
    return () => tail.close();
  }, [client]);

  useLayoutEffect(() => {
    const element = scroller.current;
    if (follow && element && lines.length > 0) element.scrollTop = element.scrollHeight;
  }, [lines, follow]);

  return (
    <Sheet
      {...props}
      size="large"
      title={t('settings.logs.title')}
      footer={(close) => (
        <>
          <Switch isSelected={follow} onChange={setFollow} className={styles.follow}>
            {t('settings.logs.follow')}
          </Switch>
          <Button
            icon={<FolderSearch />}
            isDisabled={!logDir}
            onPress={() => {
              if (logDir) void host.revealInFinder(logDir);
            }}
          >
            {t(isWindows() ? 'settings.logs.windows.openFolder' : 'settings.logs.openFolder')}
          </Button>
          <Button
            icon={<Copy />}
            onPress={async () => {
              await host.copyText(lines.join('\n'));
              showToast({ title: t('settings.logs.copied'), tone: 'success' });
            }}
          >
            {t('settings.logs.copyAll')}
          </Button>
          <Button variant="primary" onPress={close}>
            {t('common.done')}
          </Button>
        </>
      )}
    >
      {/* biome-ignore lint/a11y/noNoninteractiveTabindex: the scrollable log must be reachable by keyboard */}
      <pre ref={scroller} className={styles.log} tabIndex={0} aria-live="off">
        {lines.length === 0
          ? t('settings.logs.empty')
          : lines.map((line, index) => (
              // biome-ignore lint/suspicious/noArrayIndexKey: log lines can repeat; their position is their identity
              <span key={index} className={styles.line} data-level={levelOf(line)}>
                {line}
                {'\n'}
              </span>
            ))}
      </pre>
    </Sheet>
  );
}
