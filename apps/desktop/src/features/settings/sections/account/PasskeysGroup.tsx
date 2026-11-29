import { CircleAlert, Plus } from 'lucide-react';
import { type ReactNode, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { MethodMark } from '@/features/auth/MethodMark';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { toApiError } from '@/ipc/errors';
import type { Passkey } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { useListMotion } from '@/lib/motion/useListMotion';
import { useNow } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { EmptyState } from '@/ui/EmptyState';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { Spinner } from '@/ui/Spinner';
import { PasskeyRow } from './PasskeyRow';
import { RemovePasskeyDialog } from './RemovePasskeyDialog';
import styles from './SignInGroups.module.css';
import { usePasskeyList } from './usePasskeyList';

/** Placeholder rows while the list is read, as wide as names and dates tend to be. */
const PLACEHOLDERS = [
  { name: 34, details: 62 },
  { name: 22, details: 54 },
];

function Placeholders() {
  const { t } = useTranslation();
  return (
    <>
      {PLACEHOLDERS.map((widths) => (
        <SettingsRow key={widths.name} as="li" className={styles.row} aria-hidden="true">
          <div className={styles.item}>
            <span className={styles.glyph} data-placeholder />
            <div className={styles.text}>
              <span className={styles.placeholder} style={{ width: `${widths.name}%` }} />
              <span
                className={styles.placeholder}
                data-size="small"
                style={{ width: `${widths.details}%` }}
              />
            </div>
          </div>
        </SettingsRow>
      ))}
      <li className="visually-hidden" role="status">
        {t('accountSection.passkeys.loading')}
      </li>
    </>
  );
}

/** Says, while the browser has the page that adds one, that the list waits for it. */
function Watching({ isWatching }: { isWatching: boolean }) {
  const { t } = useTranslation();
  return (
    <span className={styles.watching} role="status">
      {isWatching && (
        <>
          <Spinner size="small" />
          <span>{t('accountSection.passkeys.adding')}</span>
        </>
      )}
    </span>
  );
}

export interface PasskeysGroupProps {
  /** The server offers signing in with a passkey; without it, only someone who has some sees them. */
  isOffered: boolean;
}

/**
 * 「Passkey」: the person's passkeys with when each was made and last used, adding one in the
 * system browser, and removing one after saying what that does.
 */
export function PasskeysGroup({ isOffered }: PasskeysGroupProps) {
  const { t } = useTranslation();
  const { query, add, isOpening, isWatching } = usePasskeyList();
  const now = useNow(60_000);
  const [removing, setRemoving] = useState<Passkey | null>(null);
  const wasRemoved = useRef(false);
  const addButton = useRef<HTMLButtonElement>(null);
  const passkeys = query.data;
  // Passkeys added later open into place; removed ones fold away.
  const motion = useListMotion(passkeys, (passkey) => passkey.id);
  const error = !passkeys && query.error ? toApiError(query.error) : null;
  // A server without passkeys has no such list at all, whatever it says it offers.
  const isShown =
    error?.code !== 'not_found' && (isOffered || (passkeys !== undefined && passkeys.length > 0));

  // The removed row's button is gone; the next thing to do is adding one, so focus goes there
  // once the dialog has put focus back where it was (a frame after it closed).
  useEffect(() => {
    if (removing || !wasRemoved.current) return;
    wasRemoved.current = false;
    requestAnimationFrame(() => requestAnimationFrame(() => addButton.current?.focus()));
  }, [removing]);

  const addLabel = t('accountSection.passkeys.add');
  let content: ReactNode;
  if (error) {
    const text = describeError(error, currentLanguage());
    content = (
      <SettingsRow>
        <EmptyState
          className={styles.empty}
          headingLevel={3}
          icon={<CircleAlert />}
          title={t('accountSection.passkeys.loadFailed')}
          description={text.title}
          actions={
            <Button size="small" isPending={query.isFetching} onPress={() => void query.refetch()}>
              {t('common.retry')}
            </Button>
          }
        />
      </SettingsRow>
    );
  } else if (passkeys && motion.entries.length === 0) {
    content = (
      <SettingsRow>
        <EmptyState
          className={styles.empty}
          headingLevel={3}
          icon={<MethodMark method="passkey" />}
          title={t('accountSection.passkeys.emptyTitle')}
          description={t('accountSection.passkeys.emptyBody')}
          actions={
            <Button
              ref={addButton}
              variant="primary"
              icon={<Plus />}
              isPending={isOpening}
              onPress={add}
            >
              {addLabel}
            </Button>
          }
          footnote={isWatching ? <Watching isWatching /> : undefined}
        />
      </SettingsRow>
    );
  }

  const hasList = !content;
  return (
    <Collapse isOpen={isShown} gap="20px">
      <div {...(hasList ? motion.listProps : {})}>
        <SettingsGroup
          title={t('accountSection.passkeys.title')}
          description={t('accountSection.passkeys.description')}
          asList={hasList}
          footer={
            hasList && passkeys ? (
              <span className={styles.footer}>
                <Button
                  ref={addButton}
                  size="small"
                  icon={<Plus />}
                  isPending={isOpening}
                  onPress={add}
                >
                  {addLabel}
                </Button>
                <Watching isWatching={isWatching} />
              </span>
            ) : undefined
          }
        >
          {content ??
            (passkeys ? (
              motion.entries.map((entry) => (
                <PasskeyRow
                  key={entry.key}
                  passkey={entry.item}
                  now={now}
                  onRemove={setRemoving}
                  motion={motion.rowProps(entry)}
                />
              ))
            ) : (
              <Placeholders />
            ))}
        </SettingsGroup>
      </div>
      {removing && (
        <RemovePasskeyDialog
          isOpen
          passkey={removing}
          onRemoved={() => {
            wasRemoved.current = true;
          }}
          onOpenChange={(isOpen) => {
            if (!isOpen) setRemoving(null);
          }}
        />
      )}
    </Collapse>
  );
}
