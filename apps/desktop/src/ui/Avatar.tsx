import { type CSSProperties, useState } from 'react';
import type { Color } from '@/ipc/types';
import styles from './Avatar.module.css';
import { classNames } from './classNames';

export interface AvatarProps {
  name: string;
  color: Color;
  size?: 'tiny' | 'small' | 'medium' | 'large' | 'xlarge';
  /** The account's own picture (a `data:` URL); its initial shows until it loads, or if it fails. */
  picture?: string | null;
  className?: string;
}

const segmenter = typeof Intl.Segmenter === 'function' ? new Intl.Segmenter() : null;

/** The first visible character of a name, so 「工作」 shows 工 and "work" shows W. */
export function initialOf(name: string): string {
  const trimmed = name.trim();
  const first = segmenter
    ? segmenter.segment(trimmed)[Symbol.iterator]().next().value?.segment
    : [...trimmed][0];
  return (first ?? '?').toLocaleUpperCase();
}

/**
 * A rounded square with the account's picture, or its initial in its color. Decorative: names
 * sit beside it, or in the accessible name of what holds it.
 */
export function Avatar({ name, color, size = 'small', picture, className }: AvatarProps) {
  const [failed, setFailed] = useState<string | null>(null);
  // Once any picture has loaded, a newer one replaces it in place: no initial flashes between.
  const [hasLoaded, setLoaded] = useState(false);
  const source = picture && picture !== failed ? picture : null;
  const showsPicture = source !== null && hasLoaded;
  return (
    <span
      className={classNames(styles.avatar, className)}
      data-size={size}
      data-picture={showsPicture || undefined}
      style={
        {
          '--hue': `var(--hue-${color})`,
          '--hue-fill': `var(--hue-${color}-fill)`,
        } as CSSProperties
      }
      aria-hidden="true"
    >
      {!showsPicture && initialOf(name)}
      {source && (
        <img
          className={styles.picture}
          src={source}
          alt=""
          draggable={false}
          decoding="async"
          onLoad={() => setLoaded(true)}
          onError={() => {
            setFailed(source);
            setLoaded(false);
          }}
        />
      )}
    </span>
  );
}
