import { useQueryClient } from '@tanstack/react-query';
import { type FormEvent, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { toApiError } from '@/ipc/errors';
import { useDaemonMutation } from '@/ipc/mutations';
import type { ApiError } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { TextArea } from '@/ui/TextArea';
import { TextField } from '@/ui/TextField';
import { showToast } from '@/ui/Toast';
import { devKeys } from '../devKeys';
import { HintWithCount } from '../FieldCount';
import styles from './Apply.module.css';
import {
  APPLICATION_LIMITS,
  APPLICATIONS_PER_DAY,
  type ApplicationDraft,
  type ApplicationField,
  characters,
  fieldProblem,
  isComplete,
  refusedField,
  toApplication,
} from './applicationDraft';

export interface ApplicationFormProps {
  member: string;
  initial: ApplicationDraft;
  /** Applying again: back to the store's answer without sending. */
  onCancel?: () => void;
  /** Sent: the store's answer is in the cache, and the page shows it in place of the form. */
  onSent?: () => void;
  autoFocus?: boolean;
}

/**
 * The four answers the store asks for, each with what it is for and how much room is left. 送出
 * waits until every answer fits; what the store still refuses is said beside its field.
 */
export function ApplicationForm({
  member,
  initial,
  onCancel,
  onSent,
  autoFocus = false,
}: ApplicationFormProps) {
  const { t } = useTranslation();
  const format = useFormat();
  const cache = useQueryClient();
  const [draft, setDraft] = useState(initial);
  /** Fields typed in and then left: only these say they are empty. */
  const [edited, setEdited] = useState<ReadonlySet<ApplicationField>>(() => new Set());
  const [left, setLeft] = useState<ReadonlySet<ApplicationField>>(() => new Set());
  const [refused, setRefused] = useState<ApplicationField | null>(null);
  const [error, setError] = useState<ApiError | null>(null);
  const apply = useDaemonMutation('developer.apply', {
    onSuccess: (state) => {
      cache.setQueryData(devKeys.application(member), state);
      showToast({ title: t('developer.apply.sent'), tone: 'success' });
      onSent?.();
    },
    onError: (failure) => {
      const problem = toApiError(failure);
      const field = refusedField(problem);
      if (field) {
        setRefused(field);
      } else if (problem.code === 'application_pending' || problem.code === 'already_developer') {
        // Sent from elsewhere, or approved meanwhile: the page shows where it stands instead.
        void cache.invalidateQueries({ queryKey: devKeys.application(member) });
        void cache.invalidateQueries({ queryKey: devKeys.status, exact: true });
      } else {
        setError(problem);
      }
    },
  });
  const complete = isComplete(draft);
  // The store's daily limit, said as a wait people can read rather than a count of seconds.
  const retryAfter = Number(error?.code === 'rate_limited' ? error.params?.retryAfter : NaN);
  const rateHint =
    retryAfter > 0
      ? t('developer.apply.rateLimited', {
          count: APPLICATIONS_PER_DAY,
          time: format.duration(retryAfter * 1000),
        })
      : undefined;

  const send = (event: FormEvent) => {
    event.preventDefault();
    if (!complete || apply.isPending) return;
    setError(null);
    setRefused(null);
    apply.mutate(toApplication(draft));
  };

  const fieldProps = (field: ApplicationField) => {
    const value = draft[field];
    const problem = fieldProblem(field, value);
    const message =
      refused === field
        ? t('developer.apply.problem.refused')
        : problem === 'tooLong'
          ? t('developer.apply.problem.tooLong', { limit: APPLICATION_LIMITS[field] })
          : problem === 'empty' && edited.has(field) && left.has(field)
            ? t('developer.apply.problem.empty')
            : undefined;
    return {
      value,
      onChange: (next: string) => {
        setDraft((current) => ({ ...current, [field]: next }));
        setEdited((current) => (current.has(field) ? current : new Set(current).add(field)));
        if (refused === field) setRefused(null);
      },
      onBlur: () =>
        setLeft((current) => (current.has(field) ? current : new Set(current).add(field))),
      errorMessage: message,
      isInvalid: message !== undefined,
      isReadOnly: apply.isPending,
      description: (
        <HintWithCount
          hint={t(`developer.apply.field.${field}.hint`)}
          count={characters(value)}
          limit={APPLICATION_LIMITS[field]}
        />
      ),
    };
  };

  return (
    <form className={styles.form} onSubmit={send} noValidate>
      <TextField
        {...fieldProps('displayName')}
        label={t('developer.apply.field.displayName.label')}
        autoComplete="nickname"
        autoFocus={autoFocus}
      />
      <TextField
        {...fieldProps('contact')}
        label={t('developer.apply.field.contact.label')}
        autoComplete="email"
        spellCheck="false"
      />
      <TextField
        {...fieldProps('portfolio')}
        label={
          <>
            {t('developer.apply.field.portfolio.label')}
            <span className={styles.optional}>{t('common.optional')}</span>
          </>
        }
        autoComplete="url"
        spellCheck="false"
      />
      <TextArea
        {...fieldProps('reason')}
        label={t('developer.apply.field.reason.label')}
        rows={5}
        className={styles.reason}
      />
      <Collapse isOpen={error !== null} gap="16px">
        {error && <ErrorNotice error={error} hint={rateHint} />}
      </Collapse>
      <div className={styles.formFooter}>
        <p className={styles.formNote}>
          {complete ? t('developer.apply.ready') : t('developer.apply.incomplete')}
        </p>
        <div className={styles.formActions}>
          {onCancel && (
            <Button isDisabled={apply.isPending} onPress={onCancel}>
              {t('common.cancel')}
            </Button>
          )}
          <Button
            type="submit"
            variant="primary"
            isDisabled={!complete}
            isPending={apply.isPending}
          >
            {t('developer.apply.send')}
          </Button>
        </div>
      </div>
    </form>
  );
}
