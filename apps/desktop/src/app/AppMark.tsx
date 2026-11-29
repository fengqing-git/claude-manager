import { useId } from 'react';
import { classNames } from '@/ui/classNames';
import styles from './AppMark.module.css';

// The app icon's artwork without its tile, on its 1024-unit grid (icons/source/piece-1024.svg).
const BLOCK =
  'M358 240H618A118 118 0 0 1 736 358V450A26 26 0 0 1 710 476H570A94 94 0 0 0 476 570V710A26 26 0 0 1 450 736H358A118 118 0 0 1 240 618V358A118 118 0 0 1 358 240Z';
const PIECE =
  'M614.34 572.09L713.37 558.17A66 66 0 0 1 787.91 614.34L801.83 713.37A66 66 0 0 1 745.66 787.91L646.63 801.83A66 66 0 0 1 572.09 745.66L558.17 646.63A66 66 0 0 1 614.34 572.09Z';

export interface AppMarkProps {
  className?: string;
  /** The piece lifts out of its corner as the mark appears. */
  isEntering?: boolean;
}

/**
 * The app's mark: a computer's corner and the piece taken along. In the dark appearance it takes
 * the icon's dark colors, a light corner and a brighter blue.
 */
export function AppMark({ className, isEntering = false }: AppMarkProps) {
  const id = useId();
  const block = `${id}-block`;
  const piece = `${id}-piece`;
  return (
    <svg
      className={classNames(styles.mark, className)}
      viewBox="240 240 562 562"
      data-entering={isEntering || undefined}
      aria-hidden="true"
      focusable="false"
    >
      <defs>
        <linearGradient id={block} gradientUnits="userSpaceOnUse" x1="0" y1="240" x2="0" y2="760">
          <stop offset="0" className={styles.blockTop} />
          <stop offset="1" className={styles.blockBottom} />
        </linearGradient>
        <linearGradient id={piece} gradientUnits="userSpaceOnUse" x1="0" y1="540" x2="0" y2="800">
          <stop offset="0" className={styles.pieceTop} />
          <stop offset="1" className={styles.pieceBottom} />
        </linearGradient>
      </defs>
      <path d={BLOCK} fill={`url(#${block})`} />
      <path className={styles.piece} d={PIECE} fill={`url(#${piece})`} />
    </svg>
  );
}
