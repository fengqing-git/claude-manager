import { type ReactNode, useMemo } from 'react';
import styles from './QrCode.module.css';
import { encodeQr, qrPath } from './qr/encode';

/** The plate's side in CSS pixels; modules take whole pixels inside it, so edges stay sharp. */
const QR_PLATE = 232;
/** Four modules of white around the code, as the standard asks. */
const QUIET_ZONE = 4;

/**
 * A QR code, always dark on light whatever the theme, at whole pixels per module. The text is a
 * secret: it lives in the path only, never in an attribute or a label.
 */
export function QrCode({
  text,
  label,
  fallback,
}: {
  text: string;
  label: string;
  /** Shown in the plate if the text can't be a QR code (longer than version 40 holds). */
  fallback: ReactNode;
}) {
  const code = useMemo(() => {
    try {
      const matrix = encodeQr(text);
      return { units: matrix.size + QUIET_ZONE * 2, path: qrPath(matrix, QUIET_ZONE) };
    } catch {
      return null;
    }
  }, [text]);
  if (!code) return <QrPlaceholder>{fallback}</QrPlaceholder>;
  const { units, path } = code;
  const side = units * Math.max(2, Math.floor(QR_PLATE / units));
  return (
    <div className={styles.plate} data-filled>
      <svg
        className={styles.code}
        role="img"
        aria-label={label}
        width={side}
        height={side}
        viewBox={`0 0 ${units} ${units}`}
        shapeRendering="crispEdges"
      >
        <rect width={units} height={units} fill="#ffffff" />
        <path d={path} fill="#000000" />
      </svg>
    </div>
  );
}

/** The plate without a code: while one is made, or once it no longer works. */
export function QrPlaceholder({ children }: { children: ReactNode }) {
  return <div className={styles.plate}>{children}</div>;
}
