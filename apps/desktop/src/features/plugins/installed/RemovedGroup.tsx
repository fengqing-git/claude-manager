import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { calmMarks } from '@/features/store/community/memberText';
import { languageTag, toLanguage } from '@/i18n';
import type { RemovedPlugin } from '@/ipc/types';
import { spacedCjk } from '@/lib/format';
import { initialOf } from '@/ui/Avatar';
import { Button } from '@/ui/Button';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { showToast } from '@/ui/Toast';
import styles from './InstalledPlugins.module.css';
import { useRestorePlugin } from './usePlugins';

function dayOf(at: string, language: string): string {
  const locale = languageTag(toLanguage(language));
  return spacedCjk(
    new Date(at).toLocaleDateString(locale, { month: 'long', day: 'numeric' }),
    locale,
  );
}

/** Plugins uninstalled in the last days, whose data is kept until they can no longer return. */
export function RemovedGroup({ removed }: { removed: readonly RemovedPlugin[] }) {
  const { t, i18n } = useTranslation();
  const showError = useErrorToast();
  const restore = useRestorePlugin();
  if (removed.length === 0) return null;
  return (
    <SettingsGroup title={t('plugins.removed.title')} asList>
      {removed.map((plugin) => (
        <SettingsRow
          key={plugin.id}
          as="li"
          label={
            <span className={styles.removedLabel}>
              <span className={styles.removedIcon} aria-hidden="true">
                {initialOf(plugin.name)}
              </span>
              <span className={styles.removedText}>
                <span className={styles.removedName}>{plugin.name}</span>
                <span className={styles.removedSub}>
                  {t('plugins.removed.until', {
                    version: plugin.version,
                    date: dayOf(plugin.restorableUntil, i18n.language),
                  })}
                </span>
              </span>
            </span>
          }
        >
          <Button
            size="small"
            aria-label={t('plugins.removed.restoreName', { name: plugin.name })}
            isPending={restore.isPending && restore.variables === plugin.id}
            isDisabled={restore.isPending}
            onPress={() =>
              restore.mutate(plugin.id, {
                onSuccess: () =>
                  showToast({
                    title: t('plugins.removed.restored', { name: calmMarks(plugin.name) }),
                    tone: 'success',
                  }),
                onError: (error) => showError(error),
              })
            }
          >
            {t('plugins.removed.restore')}
          </Button>
        </SettingsRow>
      ))}
    </SettingsGroup>
  );
}
