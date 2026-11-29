import styles from './TrafficLights.module.css';

/**
 * Stand-ins for the window buttons when the page runs in a browser. In the app the
 * system draws the real ones in this spot.
 */
export function TrafficLights({ floating = false }: { floating?: boolean }) {
  return (
    <div className={styles.lights} data-floating={floating || undefined} aria-hidden="true">
      <span />
      <span />
      <span />
    </div>
  );
}
