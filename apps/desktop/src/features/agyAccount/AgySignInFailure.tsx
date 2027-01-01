import { useTranslation } from 'react-i18next';
import { useProxyFix } from '@/features/errors/useProxyFix';
import type { InstanceView } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { InlineError } from '@/ui/InlineError';
import { signInFailureText } from './agyText';
import type { AgySignInFlow } from './useAgySignIn';

/** Why signing in with a Google account came to nothing, with the same way again. */
export function AgySignInFailure({
  view,
  signIn,
  onCancel,
}: {
  view: InstanceView;
  signIn: AgySignInFlow;
  onCancel: () => void;
}) {
  const { t } = useTranslation();
  const fixOf = useProxyFix();
  const { way, error } = signIn;
  if (!error) return null;
  const fix = fixOf(error, view.instance.id);
  return (
    <div role="alert">
      <InlineError
        title={t('agy.account.signIn.failed')}
        hint={signInFailureText(t, error, view)}
        details={{ code: error.code, message: error.message, detail: error.params?.detail }}
        actions={
          <>
            <Button size="small" variant="plain" onPress={onCancel}>
              {t('common.cancel')}
            </Button>
            <Button
              size="small"
              variant={fix ? 'secondary' : 'primary'}
              onPress={() => signIn.start(way)}
            >
              {t('agy.account.signIn.startOver')}
            </Button>
            {fix && (
              <Button size="small" variant="primary" onPress={fix.onAction}>
                {fix.label}
              </Button>
            )}
          </>
        }
      />
    </div>
  );
}
