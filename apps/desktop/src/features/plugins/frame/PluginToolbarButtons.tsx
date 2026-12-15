import { Button as AriaButton, DialogTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { PluginIcon } from '@/features/plugins/installed/PluginIcon';
import { Popover } from '@/ui/Popover';
import { Tooltip } from '@/ui/Tooltip';
import { MainWindowPluginFrames } from './environment';
import { OtherText } from './OtherText';
import { PluginFrame } from './PluginFrame';
import styles from './PluginToolbarButtons.module.css';
import { type PlacedPage, useEnabledPages } from './usePlugins';

function PluginButton({ page }: { page: PlacedPage }) {
  const { t } = useTranslation();
  const { plugin, placement } = page;
  const title = placement.title || plugin.name;
  const label =
    title === plugin.name
      ? title
      : t('pluginFrames.toolbarButton', { page: title, plugin: plugin.name });
  return (
    <DialogTrigger>
      <Tooltip content={label}>
        <AriaButton aria-label={label} className={styles.button}>
          <PluginIcon plugin={plugin} size={16} />
        </AriaButton>
      </Tooltip>
      <Popover placement="bottom end" aria-label={label} className={styles.popover}>
        <header className={styles.header}>
          <PluginIcon plugin={plugin} size={16} />
          <OtherText className={styles.title}>{title}</OtherText>
          {title !== plugin.name && <OtherText className={styles.owner}>{plugin.name}</OtherText>}
        </header>
        <div className={styles.body}>
          <MainWindowPluginFrames>
            <PluginFrame plugin={plugin} placement={placement} density="compact" />
          </MainWindowPluginFrames>
        </div>
      </Popover>
    </DialogTrigger>
  );
}

/** A button for each plugin page placed in the workspace toolbar; each opens it in a popover. */
export function PluginToolbarButtons() {
  const pages = useEnabledPages('toolbar');
  if (pages.length === 0) return null;
  return (
    <div className={styles.capsule}>
      {pages.map((page) => (
        <PluginButton key={`${page.plugin.id}\n${page.placement.id}`} page={page} />
      ))}
    </div>
  );
}
