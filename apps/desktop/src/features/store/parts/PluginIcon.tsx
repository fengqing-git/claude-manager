import type { CSSProperties } from 'react';
import { initialOf } from '@/ui/Avatar';
import { classNames } from '@/ui/classNames';
import { useInstalledIcon } from '../data/useInstalledIcon';
import { useStoreImage } from '../data/useStoreImage';
import styles from './PluginIcon.module.css';

const HUES = ['blue', 'purple', 'pink', 'orange', 'teal', 'green', 'graphite', 'yellow'] as const;

/** The same colour for the same plugin, wherever its initial stands in for its icon. */
function hueOf(key: string): (typeof HUES)[number] {
  let hash = 0;
  for (const character of key) hash = (hash * 31 + (character.codePointAt(0) ?? 0)) >>> 0;
  return HUES[hash % HUES.length] ?? 'blue';
}

export interface PluginIconProps {
  /** The store's path for the icon, which the background service fetches; null when none. */
  path: string | null;
  /** An installed plugin's id, whose own icon serves when there is no store path. */
  installed?: string;
  name: string;
  /** Keeps the fallback's colour steady when the name changes language. */
  slug: string;
  size: 28 | 36 | 40 | 48 | 56 | 64 | 96;
  /** Paused for maintenance: still readable, plainly at rest. */
  isMuted?: boolean;
  className?: string;
}

/**
 * A plugin's icon in the app's own frame: developers hand in a full square, and every place
 * rounds it the same way. Without one, the name's first character in a colour of its own.
 */
export function PluginIcon({
  path,
  installed,
  name,
  slug,
  size,
  isMuted,
  className,
}: PluginIconProps) {
  const store = useStoreImage(path);
  const local = useInstalledIcon(path === null ? (installed ?? null) : null);
  const src = store.src ?? local.src;
  const isLoading = store.isLoading || local.isLoading;
  return (
    <span
      className={classNames(styles.icon, className)}
      style={{ '--_size': `${size}px` } as CSSProperties}
      data-muted={isMuted || undefined}
      data-state={src ? 'image' : isLoading ? 'loading' : 'initial'}
      data-hue={hueOf(slug)}
      aria-hidden="true"
    >
      {src ? (
        <img className={styles.image} src={src} alt="" draggable={false} />
      ) : (
        !isLoading && <span className={styles.initial}>{initialOf(name)}</span>
      )}
    </span>
  );
}
