import { useQueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { toApiError } from '@/ipc/errors';
import { upsertBy } from '@/ipc/events';
import { useDaemonMutation } from '@/ipc/mutations';
import { queryKeys } from '@/ipc/queryKeys';
import type { CrewLineup } from '@/ipc/types';
import { announce } from '@/ui/LiveRegion';
import { showToast } from '@/ui/Toast';
import { refusalReason, useRefusal } from '../useRefusal';
import { type LineupDraft, membersOf } from './draft';
import { useLineupDraft } from './store';

export interface LineupDecision {
  draft: LineupDraft;
  setDraft: (draft: LineupDraft) => void;
  isApplying: boolean;
  isDismissing: boolean;
  apply: () => void;
  dismiss: () => void;
}

/** A lineup's card and its pinned copy decide it the same way. */
export function useLineupDecision(lineup: CrewLineup): LineupDecision {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const refuse = useRefusal();
  const [draft, setDraft] = useLineupDraft(lineup);
  // The answer goes into the list at once, ahead of its event.
  const options = {
    onSuccess: (decided: CrewLineup) => {
      queryClient.setQueryData<CrewLineup[]>(queryKeys.crewLineups(decided.project), (list) =>
        upsertBy(list ?? [], decided, (each) => each.id),
      );
      announce(
        t(
          decided.state === 'applied' ? 'crewLineup.lineup.applied' : 'crewLineup.lineup.dismissed',
        ),
      );
    },
    onError: (error: Error) => {
      if (refusalReason(toApiError(error)) === 'decided') {
        showToast({ title: t('crew.refused.decided') });
        void queryClient.invalidateQueries({ queryKey: queryKeys.crewLineups(lineup.project) });
      } else refuse(error);
    },
  };
  const applying = useDaemonMutation('crew.applyLineup', options);
  const dismissing = useDaemonMutation('crew.dismissLineup', options);
  const isBusy = applying.isPending || dismissing.isPending;
  return {
    draft,
    setDraft,
    isApplying: applying.isPending,
    isDismissing: dismissing.isPending,
    apply: () => {
      if (isBusy || draft.cards.length === 0) return;
      const members = membersOf(draft);
      applying.mutate({ lineup: lineup.id, ...(members ? { members } : {}) });
    },
    dismiss: () => {
      if (!isBusy) dismissing.mutate({ lineup: lineup.id });
    },
  };
}
