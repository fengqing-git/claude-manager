import { Smartphone, TabletSmartphone } from 'lucide-react';
import type { PhonePlatform } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import styles from './PhoneGlyph.module.css';

export interface PhoneGlyphProps {
  platform: PhonePlatform;
  size?: 'small' | 'large';
  /** A green dot at the corner while the server sees it online; the text says so too. */
  isOnline?: boolean;
  className?: string;
}

/** A quiet tile with the phone's outline, the same in the list, its sheet and a request. */
export function PhoneGlyph({ platform, size = 'small', isOnline, className }: PhoneGlyphProps) {
  return (
    <span
      className={classNames(styles.glyph, className)}
      data-size={size}
      data-online={isOnline || undefined}
      aria-hidden="true"
    >
      {platform === 'other' ? <TabletSmartphone /> : <Smartphone />}
    </span>
  );
}
