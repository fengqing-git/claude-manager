import { CircleAlert } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { currentLanguage, serverLanguage } from '@/i18n';
import { useResolvedTheme } from '@/lib/useResolvedTheme';
import { Button } from '@/ui/Button';
import { Spinner } from '@/ui/Spinner';
import styles from './TurnstileFrame.module.css';
import { originOf, readTurnstileMessage, type TurnstileAction, turnstileUrl } from './turnstile';

/** How long the page may take to load before it counts as failed. */
const LOAD_TIMEOUT = 20_000;

type FrameState = 'loading' | 'shown' | 'failed';

export interface TurnstileFrameProps {
  /** `status.server.url`: only messages from its origin count. */
  serverUrl: string;
  /** `status.server.turnstileUrl`. */
  pageUrl: string;
  action: TurnstileAction;
  /** Changing it loads a fresh widget, as after a token was used. */
  resetKey: number;
  /** A token the page vouched for; null when there is none (yet, or any more). */
  onToken: (token: string | null) => void;
  isInvalid?: boolean;
  /** Ids of the text that describes a problem with the check. */
  'aria-describedby'?: string;
  /** Moves focus to the check once it can take it: the widget, or 「重新載入」. */
  shouldTakeFocus?: boolean;
  onFocusTaken?: () => void;
}

/**
 * Cloudflare Turnstile, from the server's own page in a frame of the widget's size. Reloads for
 * each action, language, and theme, and offers to reload when it can't be shown.
 */
export function TurnstileFrame({
  serverUrl,
  pageUrl,
  action,
  resetKey,
  onToken,
  isInvalid,
  'aria-describedby': describedBy,
  shouldTakeFocus = false,
  onFocusTaken,
}: TurnstileFrameProps) {
  const { t } = useTranslation();
  const theme = useResolvedTheme();
  const container = useRef<HTMLDivElement>(null);
  const frame = useRef<HTMLIFrameElement>(null);
  const [attempt, setAttempt] = useState(0);
  const [state, setState] = useState<FrameState>('loading');
  /** Focus was moved to the widget, which draws no ring of its own on its frame. */
  const [hasFocusArrived, setFocusArrived] = useState(false);
  const latestOnToken = useRef(onToken);
  latestOnToken.current = onToken;
  const latestOnFocusTaken = useRef(onFocusTaken);
  latestOnFocusTaken.current = onFocusTaken;

  const serverOrigin = originOf(serverUrl);
  const src = turnstileUrl(pageUrl, serverUrl, {
    action,
    lang: serverLanguage(currentLanguage()),
    theme,
    origin: window.location.origin,
  });
  const frameKey = `${src}#${resetKey}#${attempt}`;

  // Every new page starts without a token, and fails if it never finishes loading.
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new frameKey is a new page to wait for
  useEffect(() => {
    latestOnToken.current(null);
    setFocusArrived(false);
    const unusable = !src || (typeof navigator !== 'undefined' && navigator.onLine === false);
    setState(unusable ? 'failed' : 'loading');
    if (unusable) return;
    const timer = window.setTimeout(
      () => setState((current) => (current === 'loading' ? 'failed' : current)),
      LOAD_TIMEOUT,
    );
    return () => window.clearTimeout(timer);
  }, [frameKey, src]);

  useEffect(() => {
    const onMessage = (event: MessageEvent) => {
      const message = readTurnstileMessage(event, serverOrigin, frame.current?.contentWindow);
      if (!message) return;
      if (message.type === 'token') {
        setState('shown');
        latestOnToken.current(message.token);
      } else if (message.type === 'expired') {
        latestOnToken.current(null);
      } else {
        setState('failed');
        latestOnToken.current(null);
      }
    };
    window.addEventListener('message', onMessage);
    return () => window.removeEventListener('message', onMessage);
  }, [serverOrigin]);

  // A placeholder can't be used, so focus waits for the widget or for the way to reload it.
  useEffect(() => {
    if (!shouldTakeFocus || state === 'loading') return;
    const target =
      state === 'shown' ? frame.current : container.current?.querySelector<HTMLElement>('button');
    target?.focus({ preventScroll: true });
    setFocusArrived(state === 'shown' && document.activeElement === target);
    latestOnFocusTaken.current?.();
  }, [shouldTakeFocus, state]);

  return (
    <div
      ref={container}
      className={styles.frame}
      data-state={state}
      data-invalid={isInvalid || undefined}
    >
      {src && state !== 'failed' && (
        <iframe
          key={frameKey}
          ref={frame}
          className={styles.iframe}
          src={src}
          title={t('turnstile.title')}
          aria-describedby={describedBy}
          data-focus-arrived={hasFocusArrived || undefined}
          onBlur={() => setFocusArrived(false)}
          onLoad={() => setState((current) => (current === 'loading' ? 'shown' : current))}
        />
      )}
      {state === 'loading' && (
        <div className={styles.placeholder} role="status">
          <Spinner size="small" />
          <span>{t('turnstile.loading')}</span>
        </div>
      )}
      {state === 'failed' && (
        <div className={styles.placeholder} data-failed>
          <CircleAlert className={styles.failedIcon} aria-hidden="true" />
          <span className={styles.failedText} role="alert">
            {t('turnstile.failed')}
          </span>
          <Button size="small" onPress={() => setAttempt((count) => count + 1)}>
            {t('turnstile.reload')}
          </Button>
        </div>
      )}
    </div>
  );
}
