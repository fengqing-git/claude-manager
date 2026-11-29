import { Info, KeyRound, Layers2 } from 'lucide-react';
import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Spinner } from '@/ui/Spinner';
import { GateWindow } from './GateWindow';
import styles from './KeychainPrompt.module.css';

/** Said a moment after the panel appears, so screen readers announce it after the title. */
const SAY_PROGRESS_AFTER = 400;
/** A quoted button name, as each language quotes it. */
const QUOTED = /([「“"][^」”"]+[」”"])/;

/** Keeps the quoted button name on one line: 「永遠／允許」 reads badly. */
function withButtonName(text: string) {
  return text.split(QUOTED).map((part, index) =>
    index % 2 === 1 ? (
      // biome-ignore lint/suspicious/noArrayIndexKey: the parts of one fixed string
      <span key={index} className={styles.buttonName}>
        {part}
      </span>
    ) : (
      part
    ),
  );
}

/**
 * macOS asks whether the background service may read what it keeps in the keychain, and the
 * service waits for the answer. Restarting it would only ask again, so the window says where the
 * prompt is and what to press, and goes on by itself once access is allowed.
 */
export function KeychainPrompt() {
  const { t } = useTranslation();
  const [isSaid, setSaid] = useState(false);
  useEffect(() => {
    const timer = window.setTimeout(() => setSaid(true), SAY_PROGRESS_AFTER);
    return () => window.clearTimeout(timer);
  }, []);
  return (
    <GateWindow>
      <div className={styles.prompt}>
        <KeyRound className={styles.icon} aria-hidden="true" />
        <h1 className={styles.title} tabIndex={-1} data-page-title>
          {t('authGate.keychain.title')}
        </h1>
        <p className={styles.body}>{withButtonName(t('authGate.keychain.body'))}</p>
        {/* Present before anything is said in it, so the line is announced. */}
        <p className={styles.progress} role="status">
          {isSaid && (
            <span className={styles.progressLine}>
              <Spinner size="small" />
              {t('authGate.keychain.progress')}
            </span>
          )}
        </p>
        <ul className={styles.help}>
          <li className={styles.helpItem}>
            <Info className={styles.helpIcon} aria-hidden="true" />
            <span>{withButtonName(t('authGate.keychain.note'))}</span>
          </li>
          <li className={styles.helpItem}>
            <Layers2 className={styles.helpIcon} aria-hidden="true" />
            <span>{t('authGate.keychain.hint')}</span>
          </li>
        </ul>
      </div>
    </GateWindow>
  );
}
