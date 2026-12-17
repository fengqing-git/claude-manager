import type { CSSProperties } from 'react';
import { PluginIcon } from '@/features/plugins/installed/PluginIcon';
import styles from '@/features/plugins/installed/PluginIcon.module.css';
import { useInstalledPlugins } from '@/features/plugins/installed/usePlugins';
import { initialOf } from '@/ui/Avatar';

/** The icon of the plugin that asked; its initial once it is no longer installed. */
export function GrantPluginIcon({
  plugin,
  name,
  size,
}: {
  plugin: string;
  name: string;
  size: number;
}) {
  const { data } = useInstalledPlugins();
  const installed = data?.plugins.find((entry) => entry.id === plugin);
  if (installed) return <PluginIcon plugin={installed} size={size} />;
  return (
    <span
      className={styles.icon}
      style={{ '--_size': `${size}px` } as CSSProperties}
      aria-hidden="true"
    >
      <span className={styles.initial}>{initialOf(name)}</span>
    </span>
  );
}
