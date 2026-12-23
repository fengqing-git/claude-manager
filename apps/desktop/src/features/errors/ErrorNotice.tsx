import { useTranslation } from 'react-i18next';
import { describeAccountError } from '@/features/accounts/hiddenProxy';
import { currentLanguage } from '@/i18n';
import { useInstances } from '@/ipc/queries';
import type { ApiError } from '@/ipc/types';
import { isWindows } from '@/lib/platform';
import { Button } from '@/ui/Button';
import { InlineError } from '@/ui/InlineError';
import {
  type ErrorAction,
  type ErrorContext,
  errorInstance,
  useErrorActions,
} from './useErrorActions';

type NoticeButton = Omit<ErrorAction, 'id'> & { id: string };

export interface ErrorNoticeProps extends ErrorContext {
  error: ApiError;
  /** Overrides the catalog's title, for a sentence that names the context. */
  title?: string;
  /** Overrides the catalog's hint, where what fixes it depends on the context. */
  hint?: string;
  tone?: 'danger' | 'warn';
  /** One more line for 「詳細資訊」, in place of the Windows runtime's own detail. */
  detail?: string;
  /** Ways out that only the context knows, shown before the catalog's fixes. */
  extraActions?: readonly NoticeButton[];
  className?: string;
}

/**
 * An error from the daemon, explained with the shared catalog text and followed by the
 * buttons that fix it: the best fix last and filled, as in dialogs. The code and raw
 * message stay under 「詳細資訊」.
 */
export function ErrorNotice({
  error,
  title,
  hint,
  tone,
  detail,
  extraActions,
  className,
  ...context
}: ErrorNoticeProps) {
  const { i18n } = useTranslation();
  const { data: instances } = useInstances();
  const text = describeAccountError(
    error,
    errorInstance(instances, error, context),
    currentLanguage(),
  );
  const actions = useErrorActions(error, context);
  const runtimeDetail =
    isWindows() && error.code === 'virtualization_unavailable' ? error.params?.detail : undefined;
  const buttons: NoticeButton[] = [...(extraActions ?? []), ...actions].reverse();
  return (
    <InlineError
      title={title ?? text.title}
      hint={
        title
          ? `${text.title}${i18n.language === 'en' ? '. ' : '。'}${hint ?? text.hint}`
          : (hint ?? text.hint)
      }
      details={{ code: error.code, message: error.message, detail: detail ?? runtimeDetail }}
      tone={tone}
      className={className}
      actions={
        buttons.length > 0
          ? buttons.map((action, index) => (
              <Button
                key={action.id}
                size="small"
                variant={index === buttons.length - 1 ? 'primary' : 'secondary'}
                isPending={action.isRetry && context.isRetrying}
                onPress={action.onPress}
              >
                {action.label}
              </Button>
            ))
          : undefined
      }
    />
  );
}
