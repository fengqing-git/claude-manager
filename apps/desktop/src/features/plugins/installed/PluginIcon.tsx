import { type CSSProperties, useState } from 'react';
import type { InstalledPlugin } from '@/ipc/types';
import { initialOf } from '@/ui/Avatar';
import { classNames } from '@/ui/classNames';
import styles from './PluginIcon.module.css';
import { usePluginIcon } from './usePlugins';

/**
 * The plugin's own icon, from its package; its initial on a quiet tile until the icon loads,
 * or when it has none. Decorative: the name always sits beside it.
 */
export function PluginIcon({
  plugin,
  isMuted = false,
  size,
  className,
}: {
  plugin: InstalledPlugin;
  /** Turned off or stopped: drawn grey, as the row's other parts. */
  isMuted?: boolean;
  /** In px; the list's size when left out. */
  size?: number;
  className?: string;
}) {
  const { data: picture } = usePluginIcon(plugin);
  const [failed, setFailed] = useState<string | null>(null);
  const [loaded, setLoaded] = useState<string | null>(null);
  const source = picture && picture !== failed ? picture : null;
  return (
    <span
      className={classNames(styles.icon, className)}
      style={size === undefined ? undefined : ({ '--_size': `${size}px` } as CSSProperties)}
      data-muted={isMuted || undefined}
      data-picture={(source !== null && loaded === source) || undefined}
      aria-hidden="true"
    >
      <span className={styles.initial}>{initialOf(plugin.name)}</span>
      {source && (
        // The daemon hands out `data:` URLs only; an <img> never runs what an SVG may carry.
        <img
          className={styles.picture}
          src={source}
          alt=""
          draggable={false}
          decoding="async"
          onLoad={() => setLoaded(source)}
          onError={() => setFailed(source)}
        />
      )}
    </span>
  );
}
