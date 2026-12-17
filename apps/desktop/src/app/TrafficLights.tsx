import { useLinkedWindow } from '@/features/linkedWindow/linkedWindow';
import { detectHost, isWindows } from '@/lib/platform';
import styles from './TrafficLights.module.css';

/**
 * Stand-ins for the window buttons when the page runs in a browser. In the app the
 * system draws the real ones in this spot.
 */
export function TrafficLights() {
  if (detectHost() !== 'browser' || isWindows()) return null;
  return (
    <div className={styles.lights} aria-hidden="true">
      <span />
      <span />
      <span />
    </div>
  );
}

/** The same over a page's top left corner, unless the window has a strip of its own for them. */
export function PageTrafficLights() {
  return useLinkedWindow() ? null : <TrafficLights />;
}
