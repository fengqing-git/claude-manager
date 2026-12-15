import { CircleAlert, KeyRound, Plus } from 'lucide-react';
import { type ReactNode, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { toApiError } from '@/ipc/errors';
import { useAuthStatus } from '@/ipc/queries';
import type { DeveloperKey } from '@/ipc/types';
import { useListMotion } from '@/lib/motion/useListMotion';
import { useNow } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { EmptyState } from '@/ui/EmptyState';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { CreateKeySheet } from './CreateKeySheet';
import { DeveloperKeyRow } from './DeveloperKeyRow';
import styles from './Keys.module.css';
import { KEY_LIMITS, stateOf } from './keyDraft';
import { RevokeKeyDialog } from './RevokeKeyDialog';
import { useDeveloperKeys } from './useDeveloperKeys';

/** Placeholder rows while the list is read, as wide as names and details tend to be. */
const PLACEHOLDERS = [
  { name: 36, details: 64 },
  { name: 24, details: 58 },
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
        {t('developer.keys.loading')}
      </li>
    </>
  );
}

function CreateButton({
  isDisabled,
  isProminent,
  onPress,
}: {
  isDisabled: boolean;
  isProminent?: boolean;
  onPress: () => void;
}) {
  const { t } = useTranslation();
  return (
    <Button
      size={isProminent ? undefined : 'small'}
      variant={isProminent ? 'primary' : 'secondary'}
      icon={<Plus />}
      isDisabled={isDisabled}
      onPress={onPress}
    >
      {t('developer.keys.create')}
    </Button>
  );
}

/**
 * 「開發者金鑰」: keys for Claude Code outside the app, newest first, revoked and expired ones
 * too. A new key is shown once, in the sheet that makes it; a suspended developer still sees and
 * revokes keys but makes none.
 */
export function DeveloperKeysGroup({ isSuspended }: { isSuspended: boolean }) {
  const { t } = useTranslation();
  const member = useAuthStatus().data?.user?.id;
  const query = useDeveloperKeys(member);
  const now = useNow(60_000);
  const keys = query.data;
  const motion = useListMotion(keys, (key) => key.id);
  const [isCreating, setCreating] = useState(false);
  const [revoking, setRevoking] = useState<DeveloperKey | null>(null);

  const inUse = keys?.filter((key) => stateOf(key, now) === 'active').length ?? 0;
  const isFull = inUse >= KEY_LIMITS.keys;
  const cannotCreate = isSuspended || isFull || member === undefined;
  const note = isSuspended
    ? t('developer.keys.suspended')
    : isFull
      ? t('developer.keys.full', { limit: KEY_LIMITS.keys })
      : t('developer.keys.limit', { limit: KEY_LIMITS.keys });
  const error = !keys && query.error ? toApiError(query.error) : null;

  let content: ReactNode;
  if (error) {
    content = (
      <SettingsRow>
        <EmptyState
          className={styles.empty}
          headingLevel={3}
          icon={<CircleAlert />}
          title={t('developer.keys.loadFailed')}
          description={describeError(error, currentLanguage()).title}
          actions={
            <Button size="small" isPending={query.isFetching} onPress={() => void query.refetch()}>
              {t('common.retry')}
            </Button>
          }
        />
      </SettingsRow>
    );
  } else if (keys && motion.entries.length === 0) {
    content = (
      <SettingsRow>
        <EmptyState
          className={styles.empty}
          headingLevel={3}
          icon={<KeyRound />}
          title={t('developer.keys.emptyTitle')}
          description={t('developer.keys.emptyBody')}
          actions={
            <CreateButton isProminent isDisabled={cannotCreate} onPress={() => setCreating(true)} />
          }
          footnote={isSuspended ? t('developer.keys.suspended') : undefined}
        />
      </SettingsRow>
    );
  }

  const hasList = !content;
  return (
    <>
      <div {...(hasList ? motion.listProps : {})}>
        <SettingsGroup
          title={t('developer.keys.title')}
          description={t('developer.keys.description')}
          asList={hasList}
          footer={
            hasList && keys ? (
              <span className={styles.footer}>
                <CreateButton isDisabled={cannotCreate} onPress={() => setCreating(true)} />
                <span className={styles.note}>{note}</span>
              </span>
            ) : undefined
          }
        >
          {content ??
            (keys ? (
              motion.entries.map((entry) => (
                <DeveloperKeyRow
                  key={entry.key}
                  devKey={entry.item}
                  now={now}
                  onRevoke={setRevoking}
                  motion={motion.rowProps(entry)}
                />
              ))
            ) : (
              <Placeholders />
            ))}
        </SettingsGroup>
      </div>
      {isCreating && member !== undefined && (
        <CreateKeySheet
          isOpen
          member={member}
          onOpenChange={(isOpen) => {
            if (!isOpen) setCreating(false);
          }}
        />
      )}
      {revoking && member !== undefined && (
        <RevokeKeyDialog
          isOpen
          member={member}
          devKey={revoking}
          onOpenChange={(isOpen) => {
            if (!isOpen) setRevoking(null);
          }}
        />
      )}
    </>
  );
}
