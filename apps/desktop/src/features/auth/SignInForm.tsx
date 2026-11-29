import { CircleAlert } from 'lucide-react';
import { type ReactNode, useEffect, useId, useState } from 'react';
import { Button as AriaButton } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import type { AuthStatus } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { fieldStyles } from '@/ui/FieldParts';
import { SegmentedControl } from '@/ui/SegmentedControl';
import { TextField } from '@/ui/TextField';
import { CodeField } from './CodeField';
import styles from './SignInScreen.module.css';
import { TurnstileFrame } from './TurnstileFrame';
import { type AuthMode, type SignInForm as FormState, useSignInForm } from './useSignInForm';
import type { TurnstileRequirement } from './useTurnstileRequirement';

/** Longer than a `Reveal` takes to close (`--duration-panel`), so its contents leave unseen. */
const CLOSED_AFTER = 320;

/** A switch to the other mode, inside a field's error: 「改用登入」. */
function SwitchLink({ children, onPress }: { children: ReactNode; onPress: () => void }) {
  return (
    <AriaButton className={styles.inlineLink} onPress={onPress}>
      {children}
    </AriaButton>
  );
}

/** Opens or closes a field with its height, so switching modes never jumps. */
function Reveal({ isOpen, children }: { isOpen: boolean; children: ReactNode }) {
  return (
    <div className={styles.reveal} data-open={isOpen || undefined}>
      <div className={styles.revealInner} inert={!isOpen}>
        {children}
      </div>
    </div>
  );
}

/** Whether a `Reveal`'s contents are still needed: while open, and until it has closed. */
function useKeptWhileClosing(isOpen: boolean): boolean {
  const [isKept, setKept] = useState(isOpen);
  useEffect(() => {
    if (isOpen) {
      setKept(true);
      return;
    }
    const timer = window.setTimeout(() => setKept(false), CLOSED_AFTER);
    return () => window.clearTimeout(timer);
  }, [isOpen]);
  return isOpen || isKept;
}

/** The texts each field shows for what went wrong, local checks first. */
function useFieldErrors(form: FormState) {
  const { t } = useTranslation();
  const { local, server } = form;
  const language = currentLanguage();
  const title = server ? describeError(server.error, language).title : '';
  const switchTo = (mode: AuthMode) => () => {
    form.setMode(mode);
    form.refs.email.current?.focus();
  };

  let email: ReactNode = local.email ? t('signIn.emailInvalid') : undefined;
  if (!email && server?.field === 'email') {
    if (server.error.code === 'email_taken') {
      email = (
        <>
          {title}
          <SwitchLink onPress={switchTo('login')}>{t('signIn.useLogin')}</SwitchLink>
        </>
      );
    } else if (server.error.code === 'email_not_registered') {
      email = (
        <>
          {title}
          <SwitchLink onPress={switchTo('register')}>{t('signIn.useRegister')}</SwitchLink>
        </>
      );
    } else {
      email = t('signIn.emailInvalid');
    }
  }

  const turnstile = local.turnstile
    ? t('signIn.needsTurnstile')
    : server?.field === 'turnstile'
      ? title
      : undefined;

  let code: ReactNode = local.code ? t('signIn.codeIncomplete') : undefined;
  if (!code && server?.field === 'code') {
    code =
      server.error.code === 'rate_limited'
        ? t('signIn.rateLimited', { seconds: form.blocked })
        : title;
  }

  return { email, turnstile, code, form: server?.field === 'form' ? server.error : null };
}

export interface SignInFormProps {
  status: AuthStatus;
  turnstile: TurnstileRequirement;
}

/**
 * Email, the human check (unless the server turned it off), and the emailed code. Signing in
 * and registering ask for the same, and both go ahead once the last digit is typed.
 */
export function SignInForm({ status, turnstile }: SignInFormProps) {
  const { t } = useTranslation();
  const form = useSignInForm(turnstile);
  const errors = useFieldErrors(form);
  const turnstileErrorId = useId();
  const { refs } = form;
  // Nothing is shown before the server answers, so the check never appears only to go away.
  const isCheckShown = form.isCheckRequired === true;
  const hasCheck = useKeptWhileClosing(isCheckShown);

  useEffect(() => {
    refs.email.current?.focus();
  }, [refs.email]);

  const sendLabel =
    form.cooldown > 0
      ? t('signIn.resendIn', { seconds: form.cooldown })
      : form.sentTo
        ? t('signIn.resend')
        : t('signIn.sendCode');

  return (
    <form
      className={styles.form}
      noValidate
      onSubmit={(event) => {
        event.preventDefault();
        // Return before any code was asked for asks for one; after that it signs in.
        if (!form.sentTo && form.code.length === 0) form.send();
        else form.submit();
      }}
    >
      <SegmentedControl<AuthMode>
        aria-label={t('signIn.modes')}
        segments={[
          { id: 'login', label: t('signIn.login') },
          { id: 'register', label: t('signIn.register') },
        ]}
        value={form.mode}
        onChange={form.setMode}
        className={styles.modes}
      />
      <div className={styles.emailAndCheck}>
        <TextField
          label={t('signIn.email')}
          type="email"
          size="large"
          autoComplete="email"
          spellCheck="false"
          placeholder={t('signIn.emailPlaceholder')}
          value={form.email}
          onChange={form.setEmail}
          inputRef={refs.email}
          errorMessage={errors.email}
        />
        <Reveal isOpen={isCheckShown}>
          {hasCheck && (
            <div className={styles.check}>
              <TurnstileFrame
                serverUrl={status.server.url}
                pageUrl={status.server.turnstileUrl}
                action={form.mode}
                resetKey={form.turnstileReset}
                onToken={form.setToken}
                isInvalid={errors.turnstile !== undefined}
                aria-describedby={errors.turnstile ? turnstileErrorId : undefined}
                shouldTakeFocus={form.wantsCheckFocus}
                onFocusTaken={form.checkFocusTaken}
              />
              {errors.turnstile && (
                <p id={turnstileErrorId} className={fieldStyles.error}>
                  <CircleAlert aria-hidden="true" />
                  <span>{errors.turnstile}</span>
                </p>
              )}
            </div>
          )}
        </Reveal>
      </div>
      <CodeField
        label={t('signIn.code')}
        value={form.code}
        onChange={form.setCode}
        onComplete={form.submit}
        handleRef={refs.code}
        errorMessage={errors.code}
        description={
          form.sentTo && <span role="status">{t('signIn.sentTo', { email: form.sentTo })}</span>
        }
        trailing={
          <Button
            size="large"
            className={styles.send}
            isPending={form.isSending}
            isDisabled={form.cooldown > 0}
            aria-label={
              form.cooldown > 0 ? t('signIn.resendInLabel', { seconds: form.cooldown }) : undefined
            }
            onPress={form.send}
          >
            {sendLabel}
          </Button>
        }
      />
      {errors.form && <ErrorNotice error={errors.form} retry={form.retry} />}
      <Button
        type="submit"
        variant="primary"
        size="large"
        className={styles.submit}
        isPending={form.isSubmitting}
        isDisabled={form.blocked > 0}
      >
        {t(form.mode === 'login' ? 'signIn.login' : 'signIn.register')}
      </Button>
    </form>
  );
}
