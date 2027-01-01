import type { TFunction } from 'i18next';
import { showToast } from '@/ui/Toast';
import type { BranchResult } from './branchActions';

/** Says that nothing was branched, and why where the person can do something about it. */
export function tellNotBranched(result: BranchResult | 'handed_over', t: TFunction): void {
  if (result === 'done' || result === 'busy' || result === 'handed_over') return;
  const words = {
    failed: [t('chat.branch.failed'), t('chat.branch.failedLead')],
    in_terminal: [t('errorReason.goesOnInTerminal.title'), t('agy.chat.branch.inTerminal')],
    changed: [
      t('errorReason.conversationChanged.title'),
      t('errorReason.conversationChanged.hint'),
    ],
    waiting: [t('chat.branch.waiting'), t('chat.branch.waitingLead')],
    under_way: [t('chat.branch.underWay'), t('chat.branch.underWayLead')],
    working: [t('chat.branch.working'), t('chat.branch.workingLead')],
  } as const;
  const [title, description] = words[result];
  if (result === 'failed') showToast({ title, description, tone: 'warn' });
  // More to read, and to do: it stays longer, and off the box.
  else showToast({ title, description, tone: 'warn', leavesBoxFree: true }, { timeout: 9000 });
}
