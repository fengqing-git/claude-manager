import { CircleAlert, Hourglass } from 'lucide-react';
import { type ComponentType, type ReactNode, useEffect, useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { withDeclinedKey } from '@/features/engines/engineText';
import type { Provider } from '@/ipc/types';
import transcript from '../ChatTranscript.module.css';
import type { ChatItem } from '../chatModel';
import { type OwnKey, useDeclinedKey, useOwnKey } from '../engine/keyInUse';
import { useOpenOnFind } from '../find/findReveal';
import { ICON_SM } from '../kit/icons';
import { useLimitWords } from '../limit/useLimit';
import { programName, providerName, takesCommands } from '../provider';
import { useAgentName, useTabProvider } from '../tabProvider';
import { ExpandButton } from '../tools/ExpandButton';
import styles from './TurnErrorRow.module.css';
import {
  isForbidden,
  isKeyRefused,
  missingVariable,
  passes,
  type TurnErrorKind,
  turnedDown,
} from './turnErrors';
import { useAgySignInAgain } from './useAgySignInAgain';
import { useCodexSignInAgain } from './useCodexSignInAgain';
import { useGoOn } from './useGoOn';
import { type SignInAgain, useSignInAgain } from './useSignInAgain';

interface RowProps {
  tabId?: string | undefined;
  item: Extract<ChatItem, { kind: 'notice' }>;
  /** Left out where the conversation has no terminal. */
  onShowTerminal?: (() => void) | undefined;
}

/**
 * A turn that ended in an error this app knows: what it means and what to do, with the program's
 * own words folded away. Trouble that passes can be gone on from right here.
 */
export function TurnErrorRow({ kind, ...props }: RowProps & { kind: TurnErrorKind }) {
  const SignInRow = SIGN_IN_ROWS[useTabProvider(props.tabId)];
  return kind === 'signIn' ? <SignInRow {...props} /> : <PlainRow {...props} kind={kind} />;
}

function PlainRow({
  tabId,
  item,
  kind,
}: Omit<RowProps, 'onShowTerminal'> & { kind: Exclude<TurnErrorKind, 'signIn'> }) {
  const { t } = useTranslation();
  const hint = useId();
  const limit = useLimitWords(item.limit ?? null, tabId);
  const { isOffered, isAsked, goOn } = useGoOn(tabId, item.id);
  // Whether the network is another one since, nobody can tell.
  const canGoOn = isOffered && (passes(kind) || kind === 'region');
  const provider = useTabProvider(tabId);
  const names = {
    name: providerName(provider),
    program: programName(provider),
    variable: missingVariable(item.detail) ?? '',
  };
  const said = () => {
    if (kind === 'limit') return limit;
    const isShortened = kind === 'overLength' && !takesCommands(provider);
    return isShortened
      ? t('codex.chat.turnFailed.overLength', names)
      : t(`chat.turnFailed.${kind}`, names);
  };
  return (
    <Row item={item} kind={kind} said={said()} hint={canGoOn ? hint : null}>
      {canGoOn && <GoOnButton hint={hint} isAsked={isAsked} onPress={goOn} />}
    </Row>
  );
}

function GoOnButton({
  hint,
  isAsked,
  onPress,
}: {
  hint: string;
  isAsked: boolean;
  onPress: () => Promise<void>;
}) {
  const { t } = useTranslation();
  return (
    <button
      type="button"
      className={transcript.errorAction}
      data-primary
      aria-describedby={hint}
      disabled={isAsked}
      onClick={() => void onPress()}
    >
      {t('common.continue')}
    </button>
  );
}

type GoOn = ReturnType<typeof useGoOn>;

function ClaudeSignInRow(props: RowProps) {
  const { t } = useTranslation();
  const { tabId, item } = props;
  const goOn = useGoOn(tabId, item.id);
  const again = useSignInAgain(tabId, goOn.isLast);
  const key = useOwnKey(tabId);
  // Refused by its name, there is one, whoever is known to be signed in.
  const refused = isKeyRefused(item.detail) ? (key ?? 'api') : key;
  const declinedBeside = useDeclinedKey(tabId);
  const [isFirst, setIsFirst] = useState(false);
  // Still true of this turn once they have signed in.
  useEffect(() => {
    if (declinedBeside === 'signed_out') setIsFirst(true);
  }, [declinedBeside]);
  const fault = refused && turnedDown(item.detail, refused);
  if (refused && fault === 'key') {
    return <KeyRefusedRow {...props} goOn={goOn} refused={refused} />;
  }
  return (
    <SignInRow
      {...props}
      goOn={goOn}
      again={again}
      isFirst={isFirst || declinedBeside === 'signed_out'}
      hasDeclinedKey={declinedBeside !== null}
      note={
        fault === 'either'
          ? t(`engine.known.still.${refused === 'token' ? 'token' : 'api'}`)
          : undefined
      }
    />
  );
}

function CodexSignInRow(props: RowProps) {
  const { tabId, item } = props;
  const goOn = useGoOn(tabId, item.id);
  const again = useCodexSignInAgain(tabId, goOn.isLast);
  const refused = useOwnKey(tabId);
  if (refused && turnedDown(item.detail, refused) === 'key') {
    return <KeyRefusedRow {...props} goOn={goOn} refused={refused} />;
  }
  return <SignInRow {...props} goOn={goOn} again={again} />;
}

function AgySignInRow(props: RowProps) {
  const goOn = useGoOn(props.tabId, props.item.id);
  return <SignInRow {...props} goOn={goOn} again={useAgySignInAgain(props.tabId, goOn.isLast)} />;
}

/** Each agent is signed in on its own, and one may well be while the other is not. */
const SIGN_IN_ROWS: Readonly<Record<Provider, ComponentType<RowProps>>> = {
  claude: ClaudeSignInRow,
  codex: CodexSignInRow,
  antigravity: AgySignInRow,
};

/**
 * What it works with in place of a sign-in was refused: no sign-in mends that, only the person
 * does where it is set. Whether it is mended nobody can tell, so going on is always offered.
 */
function KeyRefusedRow({
  item,
  onShowTerminal,
  goOn: { isOffered, isAsked, goOn },
  refused,
}: RowProps & { goOn: GoOn; refused: OwnKey }) {
  const { t } = useTranslation();
  const hint = useId();
  const why = isForbidden(item.detail) ? 'forbidden' : 'refused';
  return (
    <Row
      item={item}
      kind="signIn"
      said={t(`chat.turnFailed.${why}.${refused}`)}
      hint={isOffered ? hint : null}
    >
      {(isOffered || onShowTerminal) && (
        <>
          {isOffered && <GoOnButton hint={hint} isAsked={isAsked} onPress={goOn} />}
          {onShowTerminal && (
            <button type="button" className={transcript.errorAction} onClick={onShowTerminal}>
              {t('chat.showTerminal')}
            </button>
          )}
        </>
      )}
    </Row>
  );
}

/** Its sign-in ended, or there was none yet: signing in right here, and then on from here. */
function SignInRow({
  tabId,
  item,
  onShowTerminal,
  goOn: { isLast, isOffered, isAsked, goOn },
  again,
  isFirst = false,
  hasDeclinedKey = false,
  note,
}: RowProps & {
  goOn: GoOn;
  again: SignInAgain | null;
  /** Nobody was signed in, so none ended. */
  isFirst?: boolean;
  hasDeclinedKey?: boolean;
  /** What else it may have been. */
  note?: string | undefined;
}) {
  const { t } = useTranslation();
  const hint = useId();
  const name = useAgentName(tabId);
  const isReady = again?.isReady === true;
  const asksSignIn = isLast && again?.isNeeded === true;
  const canGoOn = isOffered && isReady;
  const offersTerminal = onShowTerminal !== undefined && (isLast || !isReady);
  const words = isFirst
    ? t(isReady ? 'chat.turnFailed.signedInFirst' : 'chat.turnFailed.signInFirst', { name })
    : t(isReady ? 'chat.turnFailed.signedIn' : 'chat.turnFailed.signIn', { name });
  return (
    <Row
      item={item}
      kind="signIn"
      said={hasDeclinedKey ? withDeclinedKey(t, words) : words}
      hint={canGoOn ? hint : null}
      note={note}
    >
      {(asksSignIn || canGoOn || offersTerminal) && (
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
          {offersTerminal && (
            <button type="button" className={transcript.errorAction} onClick={onShowTerminal}>
              {t('chat.showTerminal')}
            </button>
          )}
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
  note,
  children,
}: {
  item: RowProps['item'];
  kind: TurnErrorKind;
  said: ReactNode;
  /** The id of the line on how to go on, where that is offered. */
  hint: string | null;
  note?: string | undefined;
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
        {note && <p className={styles.hint}>{note}</p>}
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
