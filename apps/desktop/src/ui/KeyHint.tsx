import { isWindows, shortcutLabel } from '@/lib/platform';
import { classNames } from './classNames';
import styles from './KeyHint.module.css';

export interface KeyHintProps {
  /**
   * A shortcut as this platform writes it, such as `⌥⌘1` or `Ctrl+Shift+1`. Keys written the
   * macOS way are spelled out on Windows.
   */
  keys: string;
  className?: string;
}

/** A keyboard shortcut shown next to a command, spelled out (`Ctrl+Shift+1`) on Windows. */
export function KeyHint({ keys, className }: KeyHintProps) {
  return (
    <kbd className={classNames(styles.hint, className)} data-spelled={isWindows() || undefined}>
      {shortcutLabel(keys)}
    </kbd>
  );
}
