import type { StartSide } from '@/app/uiPreferences';
import styles from './SideArt.module.css';

/** A window of Claude Desktop: its own title bar, the list beside a conversation. */
function DesktopArt() {
  return (
    <>
      <rect className={styles.frame} x="10.5" y="8.5" width="139" height="71" rx="9" />
      <circle className={styles.light} cx="21" cy="17.5" r="2.4" />
      <circle className={styles.light} cx="28.5" cy="17.5" r="2.4" />
      <circle className={styles.light} cx="36" cy="17.5" r="2.4" />
      <path className={styles.pane} d="M11 27H49V79H19.5A8.5 8.5 0 0 1 11 70.5Z" />
      <path className={styles.rule} d="M11 26.5H149M49.5 27V79" />
      <rect className={styles.ink} x="17" y="34" width="24" height="3" rx="1.5" />
      <rect className={styles.faint} x="17" y="42" width="18" height="3" rx="1.5" />
      <rect className={styles.faint} x="17" y="50" width="21" height="3" rx="1.5" />
      <rect className={styles.accent} x="100" y="34" width="40" height="11" rx="5.5" />
      <rect className={styles.ink} x="58" y="52" width="66" height="3" rx="1.5" />
      <rect className={styles.faint} x="58" y="59" width="52" height="3" rx="1.5" />
      <rect className={styles.field} x="58.5" y="67.5" width="81" height="6" rx="3" />
    </>
  );
}

/** A card of this app: its tabs, a prompt and its answer, a cursor that waits. */
function TerminalArt() {
  return (
    <>
      <rect className={styles.frame} x="10.5" y="8.5" width="139" height="71" rx="9" />
      <rect className={styles.tab} x="18" y="15" width="34" height="9" rx="4.5" />
      <rect className={styles.pill} x="56" y="15" width="26" height="9" rx="4.5" />
      <path className={styles.rule} d="M11 30.5H149" />
      <path className={styles.prompt} d="M20 38.5L23.5 41.5L20 44.5" />
      <rect className={styles.ink} x="28" y="40" width="56" height="3" rx="1.5" />
      <rect className={styles.faint} x="20" y="49" width="92" height="3" rx="1.5" />
      <rect className={styles.faint} x="20" y="56" width="72" height="3" rx="1.5" />
      <path className={styles.prompt} d="M20 64.5L23.5 67.5L20 70.5" />
      <rect className={styles.accent} x="28" y="64" width="5" height="7.5" rx="1" />
    </>
  );
}

/** The small picture on a side's card, drawn in the window's own colors; the chosen one in color. */
export function SideArt({
  side,
  isSelected,
  isDisabled,
}: {
  side: StartSide;
  isSelected: boolean;
  isDisabled: boolean;
}) {
  return (
    <svg
      className={styles.art}
      viewBox="0 0 160 88"
      width="160"
      height="88"
      aria-hidden="true"
      data-selected={isSelected || undefined}
      data-disabled={isDisabled || undefined}
    >
      {side === 'desktop' ? <DesktopArt /> : <TerminalArt />}
    </svg>
  );
}
