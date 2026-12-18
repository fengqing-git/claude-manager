import type { InstalledPlugin } from '@/ipc/types';
import { PluginTile, type PluginTileProps } from './PluginTile';
import { usePluginIcon } from './usePlugins';

export interface PluginIconProps extends Omit<PluginTileProps, 'name' | 'picture'> {
  plugin: InstalledPlugin;
}

/** An installed plugin's own icon, from its package. */
export function PluginIcon({ plugin, ...tile }: PluginIconProps) {
  const { data: picture } = usePluginIcon(plugin);
  return <PluginTile {...tile} name={plugin.name} picture={picture} />;
}
