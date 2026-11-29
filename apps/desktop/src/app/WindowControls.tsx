import { type ReactNode, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useHost } from '@/ipc/DaemonProvider';
import { detectHost } from '@/lib/platform';
import styles from './WindowControls.module.css';

/** The glyphs Windows itself draws (Segoe Fluent Icons, or MDL2 Assets on Windows 10). */
const FONT_GLYPHS = { minimize: '', maximize: '', restore: '', close: '' };

type Glyph = keyof typeof FONT_GLYPHS;

/** The same shapes for a browser without those fonts, on a 10px grid. */
const SVG_GLYPHS: Record<Glyph, ReactNode> = {
  minimize: <path d="M0 5.5h10" />,
  maximize: <rect x="0.5" y="0.5" width="9" height="9" rx="1.5" />,
  restore: (
    <>
      <path d="M2.5 2.5V2a1.5 1.5 0 0 1 1.5-1.5h4A1.5 1.5 0 0 1 9.5 2v4A1.5 1.5 0 0 1 8 7.5h-.5" />
      <rect x="0.5" y="2.5" width="7" height="7" rx="1.5" />
    </>
  ),
  close: <path d="M0.5 0.5l9 9M9.5 0.5l-9 9" />,
};

function GlyphMark({ glyph }: { glyph: Glyph }) {
  if (detectHost() === 'tauri') {
    return (
      <span className={styles.font} aria-hidden="true">
        {FONT_GLYPHS[glyph]}
      </span>
    );
  }
  return (
    <svg className={styles.svg} viewBox="0 0 10 10" aria-hidden="true">
      {SVG_GLYPHS[glyph]}
    </svg>
  );
}

/** Whether the window is the one in front, so the buttons can fade like the system's. */
function useWindowFocused(): boolean {
  const [isFocused, setFocused] = useState(() => document.hasFocus());
  useEffect(() => {
    const focus = () => setFocused(true);
    const blur = () => setFocused(false);
    window.addEventListener('focus', focus);
    window.addEventListener('blur', blur);
    return () => {
      window.removeEventListener('focus', focus);
      window.removeEventListener('blur', blur);
    };
  }, []);
  return isFocused;
}

/**
 * Windows 11's caption buttons, at the window's top right, for windows the system draws no
 * title bar on. Like the system's, they stay out of the Tab order; Alt+Space and Alt+F4 still
 * work, and the window's frame keeps resizing and snapping.
 */
export function WindowControls() {
  const { t } = useTranslation();
  const { windowFrame } = useHost();
  const [isMaximized, setMaximized] = useState(false);
  const isFocused = useWindowFocused();
  useEffect(() => windowFrame.onMaximizedChange(setMaximized), [windowFrame]);
  const button = (glyph: Glyph, label: string, run: () => Promise<void>) => (
    <button
      type="button"
      className={styles.button}
      data-glyph={glyph}
      tabIndex={-1}
      title={label}
      aria-label={label}
      onClick={() => void run()}
    >
      <GlyphMark glyph={glyph} />
    </button>
  );
  return (
    <div className={styles.controls} data-inactive={isFocused ? undefined : true}>
      {button('minimize', t('windowControls.minimize'), windowFrame.minimize)}
      {isMaximized
        ? button('restore', t('windowControls.restore'), windowFrame.toggleMaximize)
        : button('maximize', t('windowControls.maximize'), windowFrame.toggleMaximize)}
      {button('close', t('windowControls.close'), windowFrame.close)}
    </div>
  );
}
