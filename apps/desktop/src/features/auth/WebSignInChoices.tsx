import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import type { SignInMethods, WebSignInMethod } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { MethodMark } from './MethodMark';
import type { WebSignInControls } from './useWebSignIn';
import styles from './WebSignIn.module.css';

const ORDER: readonly WebSignInMethod[] = ['github', 'google', 'passkey'];

/** The ways the server offers, in the order the screen lists them. */
export function offeredMethods(methods: SignInMethods | undefined): WebSignInMethod[] {
  return methods ? ORDER.filter((method) => methods[method]) : [];
}

export interface WebSignInChoicesProps {
  methods: readonly WebSignInMethod[];
  controls: WebSignInControls;
}

/** Under the email form: a quiet "or", then a button for each way of signing in there. */
export function WebSignInChoices({ methods, controls }: WebSignInChoicesProps) {
  const { t } = useTranslation();
  return (
    <fieldset className={styles.choices} aria-label={t('signIn.web.group')}>
      <div className={styles.divider} aria-hidden="true">
        {t('signIn.web.or')}
      </div>
      <div className={styles.methods}>
        {methods.map((method) => (
          <Button
            key={method}
            size="large"
            className={styles.method}
            data-method={method}
            icon={<MethodMark method={method} className={styles.methodMark} />}
            isPending={controls.starting === method}
            onPress={() => controls.start(method)}
          >
            {t(`signIn.web.${method}`)}
          </Button>
        ))}
      </div>
      {controls.error && <ErrorNotice error={controls.error} />}
    </fieldset>
  );
}
