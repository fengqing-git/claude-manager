import { useQueryClient } from '@tanstack/react-query';
import { useCallback } from 'react';
import { useTranslation } from 'react-i18next';
import { describeAccountError } from '@/features/accounts/hiddenProxy';
import { toLanguage } from '@/i18n';
import { isOpenElsewhere } from '@/ipc/desktopApp';
import { toApiError } from '@/ipc/errors';
import { queryKeys } from '@/ipc/queryKeys';
import type { InstanceView } from '@/ipc/types';
import { showToast } from '@/ui/Toast';
import { type ErrorContext, errorInstance, useErrorActionResolver } from './useErrorActions';

/**
 * Shows a failed action as a toast with its best fix. Problems that belong to a place on
 * screen should use ErrorNotice there instead.
 */
export function useErrorToast() {
  const { i18n } = useTranslation();
  const queries = useQueryClient();
  const resolve = useErrorActionResolver();
  return useCallback(
    (error: unknown, context: ErrorContext = {}) => {
      // The shell's status about it asks whether to take the app over instead.
      if (isOpenElsewhere(error)) return;
      const apiError = toApiError(error);
      // Read when shown, so the function stays the same while accounts change.
      const instances = queries.getQueryData<InstanceView[]>(queryKeys.instances);
      const view = errorInstance(instances, apiError, context);
      const text = describeAccountError(apiError, view, toLanguage(i18n.language));
      const [fix] = resolve(apiError, context);
      showToast({
        title: text.title,
        description: text.hint,
        tone: 'error',
        action: fix ? { label: fix.label, onAction: fix.onPress } : undefined,
      });
    },
    [i18n.language, queries, resolve],
  );
}
