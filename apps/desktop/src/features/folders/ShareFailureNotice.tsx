import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { baseName } from '@/lib/paths';
import { Button } from '@/ui/Button';
import { InlineError } from '@/ui/InlineError';
import type { useShareFolder } from './useShareFolder';

/**
 * Why a folder couldn't be shared. Overlaps get their own buttons, since only the person
 * can decide to share more, or to replace folders that are already shared.
 */
export function ShareFailureNotice({ sharing }: { sharing: ReturnType<typeof useShareFolder> }) {
  const { t } = useTranslation();
  const failure = sharing.failure;
  if (!failure) return null;
  const { error } = failure;
  const language = currentLanguage();
  if (error.code === 'folder_inside_shared' || error.code === 'folder_contains_shared') {
    const text = describeError(error, language);
    const params = error.params ?? {};
    return (
      <InlineError
        tone="warn"
        title={text.title}
        hint={text.hint}
        details={{ code: error.code, message: error.message }}
        actions={
          error.code === 'folder_inside_shared' ? (
            <Button
              size="small"
              variant="primary"
              isPending={sharing.isSharing}
              onPress={sharing.shareOuter}
            >
              {t('folders.overlap.useOuter', { folder: baseName(params.folder ?? '') })}
            </Button>
          ) : (
            <Button
              size="small"
              variant="primary"
              isPending={sharing.isSharing}
              onPress={sharing.replaceInner}
            >
              {t('folders.overlap.replaceInner', { count: Number(params.count ?? 1) })}
            </Button>
          )
        }
      />
    );
  }
  return <ErrorNotice error={error} />;
}
