import { useParams } from '@tanstack/react-router';
import { useTranslation } from 'react-i18next';
import { PageHeader } from '@/ui/PageHeader';
import { MainWindowPluginFrames } from './environment';
import { OtherText } from './OtherText';
import { PluginFrame } from './PluginFrame';
import styles from './PluginPage.module.css';
import { usePluginBySlug } from './usePlugins';

/**
 * A plugin's page in the content area (`/plugins/<slug>/<page>`): its sidebar page, or a panel's
 * or toolbar's page opened from the installed list. It fills the area, as a sidebar page does.
 */
export function PluginPage() {
  const { t } = useTranslation();
  const params = useParams({ strict: false });
  const slug = params.slug ?? '';
  const page = params.page ?? '';
  const plugin = usePluginBySlug(slug);
  // A window's page belongs in its window.
  const placement =
    plugin?.placements.find((entry) => entry.id === page && entry.place !== 'window') ?? null;
  const title = placement?.title ?? plugin?.name ?? t('pluginFrames.untitled');
  return (
    <div className={styles.page}>
      <div className={styles.header}>
        <PageHeader
          title={<OtherText>{title}</OtherText>}
          meta={
            plugin && placement && plugin.name !== placement.title ? (
              <OtherText className={styles.meta}>{plugin.name}</OtherText>
            ) : undefined
          }
        />
      </div>
      <div className={styles.body}>
        <MainWindowPluginFrames>
          <PluginFrame
            // A missing page reads as a plugin without it: the app explains, nothing loads.
            plugin={plugin === undefined || placement ? plugin : null}
            placement={placement ?? { id: page, place: 'sidebar', entry: '', title }}
            where="sidebar"
          />
        </MainWindowPluginFrames>
      </div>
    </div>
  );
}
