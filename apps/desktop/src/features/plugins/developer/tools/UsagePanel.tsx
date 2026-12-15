import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { toLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { toApiError } from '@/ipc/errors';
import type { PluginUsage } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { InlineError } from '@/ui/InlineError';
import { Spinner } from '@/ui/Spinner';
import styles from './UsageViews.module.css';
import { useDevUsage } from './useDevUsage';

/** What a plugin did and costs, kept current while one of its views is shown. */
export function UsagePanel({
  plugin,
  children,
}: {
  plugin: string;
  children: (usage: PluginUsage) => ReactNode;
}) {
  const { t, i18n } = useTranslation();
  const usage = useDevUsage(plugin);
  if (usage.data) return children(usage.data);
  if (usage.error) {
    return (
      <InlineError
        title={t('devTools.usage.failed')}
        hint={describeError(toApiError(usage.error), toLanguage(i18n.language)).title}
        actions={
          <Button size="small" onPress={() => void usage.refetch()}>
            {t('common.retry')}
          </Button>
        }
      />
    );
  }
  return (
    <div className={styles.loading}>
      <Spinner label={t('devTools.usage.loading')} />
    </div>
  );
}

/** A view with nothing in it yet. */
export function Quiet({ children }: { children: ReactNode }) {
  return <p className={styles.quiet}>{children}</p>;
}
