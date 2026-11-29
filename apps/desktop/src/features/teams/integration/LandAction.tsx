import { GitMerge } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { toApiError } from '@/ipc/errors';
import type { TeamIntegration } from '@/ipc/types';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { announce } from '@/ui/LiveRegion';
import { asksBeforeLanding, type LandRefusal, landRefusalOf } from './integrationModel';
import { workBranchOf } from './integrationWords';
import { useLandGoal } from './useIntegrationChanges';

/**
 * 「合併到 main」: the main button once the final checks passed, a quiet one before, which asks
 * once first. A refusal goes to the line that shows it; anything else is a toast.
 */
export function LandAction({
  integration,
  merged,
  hasFinalChecks = true,
  onRefused,
  onLanded,
}: {
  integration: TeamIntegration;
  /** Tasks in the branch now: what landing early brings. */
  merged: number;
  /** The final acceptance runs a check: without one, asking first speaks of no checks. */
  hasFinalChecks?: boolean;
  onRefused: (refusal: LandRefusal | 'unknown') => void;
  onLanded: () => void;
}) {
  const { t } = useTranslation();
  const land = useLandGoal();
  const showError = useErrorToast();
  const [isAsking, setAsking] = useState(false);
  const branch = workBranchOf(integration);
  const isPassed = !asksBeforeLanding(integration);

  const run = () =>
    land.mutate(
      { goal: integration.goal, repository: integration.repository },
      {
        onSuccess: (landed) => {
          onLanded();
          announce(
            t(
              landed.landed?.isFastForward
                ? 'teamsIntegration.land.doneFast'
                : 'teamsIntegration.land.done',
              { branch: landed.landed?.into ?? branch },
            ),
          );
        },
        onError: (error) => {
          const apiError = toApiError(error);
          const refusal = landRefusalOf(apiError);
          if (refusal) onRefused(refusal);
          else if (apiError.code === 'invalid_request') onRefused('unknown');
          else showError(error);
        },
      },
    );

  return (
    <>
      <Button
        size="small"
        variant={isPassed ? 'primary' : 'secondary'}
        icon={<GitMerge />}
        isPending={land.isPending}
        onPress={() => (isPassed ? run() : setAsking(true))}
      >
        {t('teamsIntegration.land.button', { branch })}
      </Button>
      <AlertDialog
        isOpen={isAsking}
        onOpenChange={setAsking}
        icon={<GitMerge />}
        title={
          hasFinalChecks || integration.state === 'failed'
            ? t('teamsIntegration.land.confirmTitle')
            : t('teamsIntegration.land.confirmTitleNoChecks')
        }
        actions={(close) => (
          <>
            <Button autoFocus onPress={close}>
              {t('teamsIntegration.land.cancel')}
            </Button>
            <Button
              variant="primary"
              onPress={() => {
                close();
                run();
              }}
            >
              {t('teamsIntegration.land.confirm')}
            </Button>
          </>
        )}
      >
        <p>
          {integration.state === 'failed'
            ? t('teamsIntegration.land.confirmFailed', { branch })
            : hasFinalChecks
              ? t('teamsIntegration.land.confirmPending', { count: merged })
              : t('teamsIntegration.land.confirmPendingNoChecks', { count: merged })}
        </p>
        <p>{t('teamsIntegration.panel.pushNever', { branch })}</p>
      </AlertDialog>
    </>
  );
}
