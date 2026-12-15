import type { TFunction } from 'i18next';
import { CircleAlert } from 'lucide-react';
import { type ReactNode, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { useHost } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { useDaemonMutation } from '@/ipc/mutations';
import { useAuthStatus } from '@/ipc/queries';
import type { ApiError } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { EmptyState } from '@/ui/EmptyState';
import { announce } from '@/ui/LiveRegion';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { IdentityRow } from './IdentityRow';
import { LinkRow } from './LinkRow';
import styles from './Profile.module.css';
import { PROFILE_LIMITS, PROFILE_LINKS } from './profileLinks';
import { useDeveloperProfile, useKeepProfile } from './useDeveloperProfile';

const AVATAR_REASONS = ['tooLarge', 'notPicture', 'tooWide'] as const;

function isAvatarReason(value: string | undefined): value is (typeof AVATAR_REASONS)[number] {
  return AVATAR_REASONS.some((reason) => reason === value);
}

/** What went wrong with a picture, more precisely than the shared catalog can. */
function avatarText(error: ApiError, t: TFunction): { title?: string; hint?: string } {
  const reason = error.params?.reason;
  if (error.code === 'avatar_invalid' && isAvatarReason(reason)) {
    return {
      hint: t(`developer.profile.avatar.problem.${reason}`, {
        megabytes: PROFILE_LIMITS.avatarMegabytes,
        side: PROFILE_LIMITS.avatarSide,
      }),
    };
  }
  if (error.code === 'not_found' && error.params?.what === 'file') {
    return {
      title: t('developer.profile.avatar.unreadable'),
      hint: t('developer.profile.avatar.unreadableHint'),
    };
  }
  return {};
}

function Placeholders() {
  const { t } = useTranslation();
  return (
    <>
      <SettingsRow aria-hidden="true">
        <div className={styles.identity}>
          <span className={styles.picture} data-placeholder />
          <div className={styles.who}>
            <span className={styles.placeholder} style={{ width: '34%' }} />
            <span className={styles.placeholder} data-size="small" style={{ width: '62%' }} />
          </div>
        </div>
      </SettingsRow>
      {PROFILE_LINKS.map((field, index) => (
        <SettingsRow key={field} className={styles.linkRow} aria-hidden="true">
          <span className={styles.placeholder} style={{ width: `${48 - index * 8}%` }} />
        </SettingsRow>
      ))}
      <span className="visually-hidden" role="status">
        {t('developer.profile.loading')}
      </span>
    </>
  );
}

/**
 * 「開發者資料」: the picture and links the store's plugin pages show by the developer's name.
 * Links are checked here and again by the daemon (`https://` on a domain name); a picture is
 * chosen in the system's open panel and only its path is handed over, for the daemon to read,
 * check and send. A suspended developer sees the profile but changes nothing.
 */
export function DeveloperProfileGroup({ isSuspended }: { isSuspended: boolean }) {
  const { t } = useTranslation();
  const host = useHost();
  const member = useAuthStatus().data?.user?.id;
  const query = useDeveloperProfile(member);
  const keep = useKeepProfile(member ?? '');
  const [isChoosing, setChoosing] = useState(false);
  const [avatarError, setAvatarError] = useState<ApiError | null>(null);
  const setAvatar = useDaemonMutation('developer.setAvatar', {
    onSuccess: (profile) => {
      keep(profile);
      announce(t('developer.profile.avatar.sent'));
    },
    onError: (error) => setAvatarError(toApiError(error)),
  });
  const removeAvatar = useDaemonMutation('developer.removeAvatar', {
    onSuccess: (profile) => {
      keep(profile);
      announce(t('developer.profile.avatar.removed'));
    },
    onError: (error) => setAvatarError(toApiError(error)),
  });

  const state = query.data;
  const isReadOnly = isSuspended || state?.developer.suspended === true;
  const error = !state && query.error ? toApiError(query.error) : null;
  const busy = setAvatar.isPending
    ? 'sending'
    : removeAvatar.isPending
      ? 'removing'
      : isChoosing
        ? 'choosing'
        : null;

  const choose = async () => {
    setAvatarError(null);
    setChoosing(true);
    try {
      const file = await host.pickAvatarImage();
      if (file) setAvatar.mutate({ file });
    } catch (failure) {
      setAvatarError(toApiError(failure));
    } finally {
      setChoosing(false);
    }
  };

  const remove = () => {
    setAvatarError(null);
    removeAvatar.mutate(null);
  };

  let rows: ReactNode;
  if (error) {
    rows = (
      <SettingsRow>
        <EmptyState
          className={styles.empty}
          headingLevel={3}
          icon={<CircleAlert />}
          title={t('developer.profile.loadFailed')}
          description={describeError(error, currentLanguage()).title}
          actions={
            <Button size="small" isPending={query.isFetching} onPress={() => void query.refetch()}>
              {t('common.retry')}
            </Button>
          }
        />
      </SettingsRow>
    );
  } else if (state && member !== undefined) {
    rows = (
      <>
        <IdentityRow
          developer={state.developer}
          avatar={state.profile.avatar}
          isReadOnly={isReadOnly}
          busy={busy}
          onChoose={() => void choose()}
          onRemove={remove}
        />
        {PROFILE_LINKS.map((field) => (
          <LinkRow
            key={field}
            member={member}
            field={field}
            link={state.profile[field]}
            isReadOnly={isReadOnly}
          />
        ))}
      </>
    );
  } else {
    rows = <Placeholders />;
  }

  const shown = avatarError ? avatarText(avatarError, t) : null;
  return (
    <div className={styles.group}>
      <SettingsGroup
        title={t('developer.profile.title')}
        description={t('developer.profile.description')}
        footer={
          state ? (
            <span className={styles.footer}>
              {isReadOnly ? t('developer.profile.suspended') : t('developer.profile.footer')}
            </span>
          ) : undefined
        }
      >
        {rows}
      </SettingsGroup>
      {avatarError && shown && (
        <ErrorNotice error={avatarError} title={shown.title} hint={shown.hint} />
      )}
    </div>
  );
}
