import { ChevronRight } from 'lucide-react';
import { ICON_XS } from '../kit/icons';
import styles from './ExpandButton.module.css';

/** A quiet line that shows what was folded away: the rest of an output, a diff's middle. */
export function ExpandButton({
  label,
  isExpanded,
  controls,
  onPress,
  isInline,
}: {
  label: string;
  /** Omitted for a fold that goes away once opened. */
  isExpanded?: boolean;
  controls?: string;
  onPress: () => void;
  /** Inside a frame of lines, centred on its own row. */
  isInline?: boolean;
}) {
  return (
    <button
      type="button"
      className={styles.button}
      data-inline={isInline || undefined}
      data-expanded={isExpanded || undefined}
      aria-expanded={isExpanded}
      aria-controls={controls}
      onClick={onPress}
    >
      <ChevronRight {...ICON_XS} className={styles.chevron} />
      <span>{label}</span>
    </button>
  );
}
