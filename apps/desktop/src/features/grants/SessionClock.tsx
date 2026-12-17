import { clockOf } from './grantText';
import { useSecondsOf } from './useSecondsOf';

/**
 * How long a session has lasted, running: 00:12:34. A timer is silent to screen readers unless
 * they ask for it; it would speak every second.
 */
export function SessionClock({
  since,
  isDragRegion = false,
  className,
}: {
  since: string;
  /** Pressed and moved, it takes the window along. */
  isDragRegion?: boolean;
  className?: string;
}) {
  const start = Date.parse(since);
  const now = useSecondsOf(start);
  return (
    <span className={className} role="timer" data-tauri-drag-region={isDragRegion || undefined}>
      {clockOf(now - start)}
    </span>
  );
}
