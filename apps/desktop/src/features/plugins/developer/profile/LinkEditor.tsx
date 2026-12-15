import type { TFunction } from 'i18next';
import { Globe, LifeBuoy, LockKeyhole, type LucideIcon } from 'lucide-react';
import { type FormEvent, useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { toApiError } from '@/ipc/errors';
import { useDaemonMutation } from '@/ipc/mutations';
import type { ApiError } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { announce } from '@/ui/LiveRegion';
import { TextField } from '@/ui/TextField';
import styles from './Profile.module.css';
import { checkLink, PROFILE_LIMITS, type ProfileLink } from './profileLinks';
import { useKeepProfile } from './useDeveloperProfile';

export const LINK_ICONS: Record<ProfileLink, LucideIcon> = {
  website: Globe,
  support: LifeBuoy,
  privacy: LockKeyhole,
};

/** What the store or the daemon said about a link, in the words of the field. */
function refusalText(error: ApiError, field: ProfileLink, t: TFunction): string {
  if (error.code === 'invalid_request' && error.params?.field === field) {
    return t('developer.profile.link.problem.refused');
  }
  return describeError(error, currentLanguage()).title;
}

export interface LinkEditorProps {
  member: string;
  field: ProfileLink;
  link: string | null;
  label: string;
  onDone: () => void;
}

/**
 * One link in place: Return saves, Esc puts it back, and an empty field takes it off. It is
 * checked here as the daemon checks it again before sending: `https://` on a domain name.
 */
export function LinkEditor({ member, field, link, label, onDone }: LinkEditorProps) {
  const { t } = useTranslation();
  const labelId = useId();
  const keep = useKeepProfile(member);
  const [value, setValue] = useState(link ?? '');
  const [attempted, setAttempted] = useState(false);
  const [refusal, setRefusal] = useState<ApiError | null>(null);
  const save = useDaemonMutation('developer.updateProfile', {
    onSuccess: (profile, sent) => {
      keep(profile);
      announce(
        t(sent[field] ? 'developer.profile.link.saved' : 'developer.profile.link.removed', {
          label,
        }),
      );
      onDone();
    },
    onError: (error) => setRefusal(toApiError(error)),
  });

  const check = checkLink(value);
  const problem = check.kind === 'refuse' ? check.problem : null;
  // Too long shows at once; the rest once saving was tried.
  const shown = problem === 'tooLong' || attempted ? problem : null;
  const message = refusal
    ? refusalText(refusal, field, t)
    : shown
      ? t(`developer.profile.link.problem.${shown}`, { limit: PROFILE_LIMITS.linkChars })
      : undefined;

  const send = (next: string) => {
    if (save.isPending) return;
    if ((link ?? '') === next) {
      onDone();
      return;
    }
    setRefusal(null);
    save.mutate({ [field]: next });
  };

  const submit = (event?: FormEvent) => {
    event?.preventDefault();
    setAttempted(true);
    if (check.kind === 'refuse') return;
    send(check.kind === 'keep' ? check.link : '');
  };

  const Icon = LINK_ICONS[field];
  return (
    <form className={styles.editor} onSubmit={submit} noValidate>
      <Icon className={styles.linkIcon} aria-hidden="true" />
      <span id={labelId} className={styles.linkLabel}>
        {label}
      </span>
      <TextField
        className={styles.editorField}
        aria-labelledby={labelId}
        value={value}
        onChange={(next) => {
          setValue(next);
          setRefusal(null);
        }}
        onKeyDown={(event) => {
          if (event.key === 'Escape' && !save.isPending) {
            event.preventDefault();
            onDone();
          }
        }}
        placeholder="https://"
        type="url"
        inputMode="url"
        autoComplete="url"
        spellCheck="false"
        autoFocus
        errorMessage={message}
        isInvalid={message !== undefined}
      />
      <div className={styles.editorActions}>
        {link && (
          <Button
            size="small"
            tone="danger"
            aria-label={t('developer.profile.link.removeNamed', { label })}
            isDisabled={save.isPending}
            onPress={() => send('')}
          >
            {t('developer.profile.link.remove')}
          </Button>
        )}
        <span className={styles.editorSpacer} />
        <Button size="small" isDisabled={save.isPending} onPress={onDone}>
          {t('common.cancel')}
        </Button>
        <Button size="small" variant="primary" type="submit" isPending={save.isPending}>
          {t('common.save')}
        </Button>
      </div>
    </form>
  );
}
