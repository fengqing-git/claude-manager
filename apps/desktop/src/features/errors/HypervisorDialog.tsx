import { Cpu, RotateCcw } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useHost } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { InlineError } from '@/ui/InlineError';
import type { ModalProps } from '@/ui/Sheet';

type Step = 'enable' | 'restart';

/**
 * Turns on Windows Hypervisor Platform behind the administrator prompt, then offers the
 * restart it needs. Windows restarts only when the person presses the button.
 */
export function HypervisorDialog({ initialStep, ...props }: ModalProps & { initialStep: Step }) {
  const { t } = useTranslation();
  const host = useHost();
  const [step, setStep] = useState<Step>(initialStep);
  const [isWorking, setWorking] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const [failure, setFailure] = useState<string | null>(null);

  const enable = async () => {
    setWorking(true);
    setNote(null);
    setFailure(null);
    try {
      const result = await host.enableHypervisorPlatform();
      switch (result.outcome) {
        case 'enabled':
        case 'restart_required':
          setStep('restart');
          break;
        case 'cancelled':
          setNote(t('hypervisor.enable.cancelled'));
          break;
        case 'failed':
          setFailure(t('hypervisor.enable.failed', { code: result.exitCode }));
          break;
      }
    } catch (error) {
      setFailure(toApiError(error).message);
    } finally {
      setWorking(false);
    }
  };

  const restart = async () => {
    setWorking(true);
    setFailure(null);
    try {
      await host.restartWindows();
    } catch (error) {
      setFailure(toApiError(error).message);
      setWorking(false);
    }
  };

  if (step === 'restart') {
    return (
      <AlertDialog
        {...props}
        icon={<RotateCcw />}
        title={t('hypervisor.restart.title')}
        actions={(close) => (
          <>
            <Button onPress={close} isDisabled={isWorking} autoFocus>
              {t('hypervisor.restart.later')}
            </Button>
            <Button variant="primary" onPress={() => void restart()} isPending={isWorking}>
              {t('hypervisor.restart.confirm')}
            </Button>
          </>
        )}
      >
        <p>{t('hypervisor.restart.body')}</p>
        {failure && <InlineError title={failure} />}
      </AlertDialog>
    );
  }

  return (
    <AlertDialog
      {...props}
      icon={<Cpu />}
      title={t('hypervisor.enable.title')}
      actions={(close) => (
        <>
          <Button onPress={close} isDisabled={isWorking} autoFocus>
            {t('common.cancel')}
          </Button>
          <Button variant="primary" onPress={() => void enable()} isPending={isWorking}>
            {t('hypervisor.enable.confirm')}
          </Button>
        </>
      )}
    >
      <p>{t('hypervisor.enable.body')}</p>
      {isWorking && <p>{t('hypervisor.enable.working')}</p>}
      {note && <p>{note}</p>}
      {failure && <InlineError title={failure} />}
    </AlertDialog>
  );
}
