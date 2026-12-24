import { CircleAlert, Hourglass } from 'lucide-react';
import { type ReactNode, useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import transcript from '../ChatTranscript.module.css';
import type { ChatItem } from '../chatModel';
import { useOpenOnFind } from '../find/findReveal';
import { ICON_SM } from '../kit/icons';
import { useLimitWords } from '../limit/useLimit';
import { ExpandButton } from '../tools/ExpandButton';
import styles from './TurnErrorRow.module.css';
import { isKeyRefused, passes, type TurnErrorKind } from './turnErrors';
import { useGoOn } from './useGoOn';
import { useSignInAgain } from './useSignInAgain';

interface RowProps {
  tabId?: string | undefined;
  item: Extract<ChatItem, { kind: 'notice' }>;
  onShowTerminal: () => void;
}

/**
 * A turn that ended in an error this app knows: what it means and what to do, with Claude Code's
 * own words folded away. Trouble that passes can be gone on from right here.
 */
export function TurnErrorRow({ kind, ...props }: RowProps & { kind: TurnErrorKind }) {
  return kind === 'signIn' ? <SignInRow {...props} /> : <PlainRow {...props} kind={kind} />;
}

function PlainRow({
  tabId,
  item,
  kind,
}: Omit<RowProps, 'onShowTerminal'> & { kind: Exclude<TurnErrorKind, 'signIn'> }) {
  const { t } = useTranslation();
  const hint = useId();
  const limit = useLimitWords(item.limit ?? null);
  const { isOffered, isAsked, goOn } = useGoOn(tabId, item.id);
  const canGoOn = isOffered && passes(kind);
  return (
    <Row
      item={item}
      kind={kind}
      said={kind === 'limit' ? limit : t(`chat.turnFailed.${kind}`)}
      hint={canGoOn ? hint : null}
    >
      {canGoOn && (
        <button
          type="button"
          className={transcript.errorAction}
          data-primary
          aria-describedby={hint}
          disabled={isAsked}
          onClick={() => void goOn()}
        >
          {t('common.continue')}
        </button>
      )}
    </Row>
  );
}

/** Its sign-in ended: signing in again right here, and then on from here. */
function SignInRow({ tabId, item, onShowTerminal }: RowProps) {
  const { t } = useTranslation();
  const hint = useId();
  const { isLast, isOffered, isAsked, goOn } = useGoOn(tabId, item.id);
  const again = useSignInAgain(isKeyRefused(item.detail) ? undefined : tabId, isLast);
  const isReady = again?.isReady === true;
  const asksSignIn = isLast && again?.isNeeded === true;
  const canGoOn = isOffered && isReady;
  return (
    <Row
      item={item}
      kind="signIn"
      said={t(isReady ? 'chat.turnFailed.signedIn' : 'chat.turnFailed.signIn')}
      hint={canGoOn ? hint : null}
    >
      {(isLast || !isReady) && (
        <>
          {/* One button for both: the keyboard is still on it as the sign-in sheet goes. */}
          {(asksSignIn || canGoOn) && (
            <button
              type="button"
              className={transcript.errorAction}
              data-primary
              aria-describedby={canGoOn ? hint : undefined}
              disabled={isAsked}
              onClick={() => (asksSignIn ? again?.signIn() : void goOn())}
            >
              {t(asksSignIn ? 'chat.turnFailed.signInAgain' : 'common.continue')}
            </button>
          )}
          <button type="button" className={transcript.errorAction} onClick={onShowTerminal}>
            {t('chat.showTerminal')}
          </button>
        </>
      )}
    </Row>
  );
}

function Row({
  item,
  kind,
  said,
  hint,
  children,
}: {
  item: RowProps['item'];
  kind: TurnErrorKind;
  said: ReactNode;
  /** The id of the line on how to go on, where that is offered. */
  hint: string | null;
  children: ReactNode;
}) {
  const { t } = useTranslation();
  const [isOpen, setIsOpen] = useState(false);
  const words = useId();
  useOpenOnFind(() => setIsOpen(true), item.id);
  const Glyph = kind === 'limit' ? Hourglass : CircleAlert;
  return (
    <div className={styles.row} data-item-id={item.id} data-kind={kind}>
      <Glyph {...ICON_SM} className={styles.glyph} />
      <div className={styles.words}>
        <p className={styles.said} role="alert">
          {said}
        </p>
        {hint && (
          <p id={hint} className={styles.hint}>
            {t('chat.turnFailed.goOnHint')}
          </p>
        )}
        {item.detail && (
          <div className={styles.fold}>
            <ExpandButton
              label={t('common.details')}
              isExpanded={isOpen}
              controls={words}
              onPress={() => setIsOpen((open) => !open)}
            />
          </div>
        )}
        {isOpen && item.detail && (
          <p id={words} className={styles.detail} lang="en">
            {item.detail}
          </p>
        )}
      </div>
      {children && <div className={styles.actions}>{children}</div>}
    </div>
  );
}
