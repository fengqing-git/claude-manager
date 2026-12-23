import { CircleAlert, Hourglass } from 'lucide-react';
import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import transcript from '../ChatTranscript.module.css';
import type { ChatItem } from '../chatModel';
import { useOpenOnFind } from '../find/findReveal';
import { ICON_SM } from '../kit/icons';
import { useLimitWords } from '../limit/useLimit';
import { ExpandButton } from '../tools/ExpandButton';
import styles from './TurnErrorRow.module.css';
import { passes, type TurnErrorKind } from './turnErrors';
import { useGoOn } from './useGoOn';

/**
 * A turn that ended in an error this app knows: what it means and what to do, with Claude Code's
 * own words folded away. Trouble that passes can be gone on from right here.
 */
export function TurnErrorRow({
  tabId,
  item,
  kind,
  onShowTerminal,
}: {
  tabId?: string | undefined;
  item: Extract<ChatItem, { kind: 'notice' }>;
  kind: TurnErrorKind;
  onShowTerminal: () => void;
}) {
  const { t } = useTranslation();
  const [isOpen, setIsOpen] = useState(false);
  const hint = useId();
  const words = useId();
  const limit = useLimitWords(item.limit ?? null);
  const { isOffered, isAsked, goOn } = useGoOn(tabId, item.id);
  useOpenOnFind(() => setIsOpen(true), item.id);
  const canGoOn = isOffered && passes(kind);
  const Glyph = kind === 'limit' ? Hourglass : CircleAlert;
  return (
    <div className={styles.row} data-item-id={item.id} data-kind={kind}>
      <Glyph {...ICON_SM} className={styles.glyph} />
      <div className={styles.words}>
        <p className={styles.said} role="alert">
          {kind === 'limit' ? limit : t(`chat.turnFailed.${kind}`)}
        </p>
        {canGoOn && (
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
      {kind === 'signIn' && (
        <button type="button" className={transcript.errorAction} onClick={onShowTerminal}>
          {t('chat.showTerminal')}
        </button>
      )}
    </div>
  );
}
