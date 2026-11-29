import { type ReactNode, useEffect, useRef } from 'react';
import { TrafficLights } from '@/app/TrafficLights';
import { detectHost, isWindows } from '@/lib/platform';
import styles from './GateWindow.module.css';

export interface GateWindowProps {
  children: ReactNode;
  /**
   * What takes focus when the screen appears: its title (`h1[data-page-title]`), so screen
   * readers say where they are, or nothing when the screen focuses a field itself.
   */
  initialFocus?: 'title' | 'none';
}

/**
 * The whole window, before the app: signing in. The same frame as the first-run flow, a
 * draggable strip on the window buttons' line and the content centered below it.
 */
export function GateWindow({ children, initialFocus = 'title' }: GateWindowProps) {
  const stage = useRef<HTMLElement>(null);
  useEffect(() => {
    if (initialFocus !== 'title') return;
    const frame = requestAnimationFrame(() =>
      stage.current
        ?.querySelector<HTMLElement>('h1[data-page-title]')
        ?.focus({ preventScroll: true }),
    );
    return () => cancelAnimationFrame(frame);
  }, [initialFocus]);
  return (
    <div className={styles.window}>
      {detectHost() === 'browser' && !isWindows() && <TrafficLights floating />}
      <div className={styles.titlebar} data-tauri-drag-region />
      <main ref={stage} id="main" className={styles.stage}>
        {children}
      </main>
    </div>
  );
}
