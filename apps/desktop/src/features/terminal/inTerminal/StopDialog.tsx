import { SquareTerminal } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { providerName, type SaidProvider } from '@/features/claudeChat/provider';
import type { Work } from '@/features/continueInDesktop/work';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';

export interface StopDialogProps {
  /** Null once it is answered: the dialog closes. */
  work: Work | null;
  provider: SaidProvider;
  /** It stops here and goes on in the terminal. */
  onStop: () => void;
  onCancel: () => void;
}

/** The conversation still works here, and only one side may write in it: what stops if it goes. */
export function StopDialog({ work, provider, onStop, onCancel }: StopDialogProps) {
  const { t, i18n } = useTranslation();
  const { kind, tasks, queued, button } = work ?? { kind: 'busy', tasks: 0, queued: 0 };
  const name = providerName(provider);
  const cutOff = [
    t(`chat.goesOnInTerminal.ask.now.${kind}`, { count: tasks }),
    ...(kind !== 'tasks' && tasks > 0
      ? [t('chat.goesOnInTerminal.ask.tasksToo', { count: tasks })]
      : []),
    ...(queued > 0
      ? [
          button
            ? t('chat.goesOnInTerminal.ask.kept', {
                count: queued,
                button: t(`chat.queue.${button}`),
              })
            : t('chat.goesOnInTerminal.ask.queued', { count: queued }),
        ]
      : []),
  ].join(i18n.language === 'en' ? ' ' : '');
  return (
    <AlertDialog
      isOpen={work !== null}
      onOpenChange={(isOpen) => {
        if (!isOpen) onCancel();
      }}
      tone="info"
      icon={<SquareTerminal />}
      title={t(`chat.goesOnInTerminal.ask.title.${kind}`, { name })}
      actions={() => (
        <>
          <Button autoFocus onPress={onCancel}>
            {t('common.cancel')}
          </Button>
          <Button variant="primary" onPress={onStop}>
            {t('chat.goesOnInTerminal.ask.stop')}
          </Button>
        </>
      )}
    >
      <p>{t('chat.goesOnInTerminal.ask.body')}</p>
      <p>{cutOff}</p>
    </AlertDialog>
  );
}
