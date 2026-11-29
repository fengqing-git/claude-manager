import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useConnection } from '@/ipc/DaemonProvider';
import { Spinner } from '@/ui/Spinner';
import styles from './AuthGate.module.css';
import { GateProblem } from './GateProblem';
import { GateWindow } from './GateWindow';
import { KeychainPrompt } from './KeychainPrompt';
import { SignInScreen } from './SignInScreen';
import type { AuthGateState } from './useAuthGate';
import { useKeychainPrompt } from './useKeychainPrompt';

/** Waits quietly first: the status usually arrives before anyone could read a message. */
const SHOW_PROGRESS_AFTER = 700;

function Waiting() {
  const { t } = useTranslation();
  const { connection } = useConnection();
  const [isVisible, setVisible] = useState(false);
  useEffect(() => {
    const timer = window.setTimeout(() => setVisible(true), SHOW_PROGRESS_AFTER);
    return () => window.clearTimeout(timer);
  }, []);
  return (
    <GateWindow initialFocus="none">
      <div className={styles.waiting} data-visible={isVisible || undefined} role="status">
        <Spinner />
        <span>{t(connection === 'connected' ? 'common.loading' : 'banner.connecting')}</span>
      </div>
    </GateWindow>
  );
}

/**
 * Everything the main window can show before the app opens. While macOS asks about the keychain,
 * its panel stands in for both the spinner and the error: the same element, so it stays put when
 * the wait turns one into the other.
 */
export function AuthGate({ gate }: { gate: AuthGateState }) {
  const isKeychainPrompt = useKeychainPrompt(gate);
  const waiting = isKeychainPrompt ? <KeychainPrompt /> : <Waiting />;
  switch (gate.screen) {
    case 'loading':
    case 'open':
      return waiting;
    case 'error':
      return isKeychainPrompt ? <KeychainPrompt /> : <GateProblem gate={gate} />;
    case 'signIn':
      return gate.status ? <SignInScreen status={gate.status} /> : waiting;
  }
}
