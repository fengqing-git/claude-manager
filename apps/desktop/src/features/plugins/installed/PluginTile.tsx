import { type CSSProperties, useState } from 'react';
import { initialOf } from '@/ui/Avatar';
import { classNames } from '@/ui/classNames';
import styles from './PluginIcon.module.css';

export interface PluginTileProps {
  /** Its first letter stands in for the picture. */
  name: string;
  /** A `data:` URL, as the daemon hands pictures out. */
  picture: string | null | undefined;
  /** Turned off or stopped: drawn grey, as the row's other parts. */
  isMuted?: boolean;
  /** In px; the list's size when left out. */
  size?: number;
  className?: string;
}

/**
 * A plugin's picture on its tile; its initial until the picture loads, or when it has none.
 * Decorative: the name always sits beside it.
 */
export function PluginTile({ name, picture, isMuted = false, size, className }: PluginTileProps) {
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
      <span className={styles.initial}>{initialOf(name)}</span>
      {source && (
        // An <img> never runs what an SVG may carry.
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
