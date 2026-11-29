import { isWaiting } from '@/features/team/orders/orderModel';
import type { ActionSpec } from '@/features/team/orders/ReviewActions';
import { useReviewActions } from '@/features/team/orders/ReviewActions';
import type { TeamJob } from '@/ipc/types';
import { ChatButton } from '../kit/ChatButton';

function SpecButton({ spec, isPrimary }: { spec: ActionSpec; isPrimary: boolean }) {
  return (
    <ChatButton
      variant={isPrimary ? 'primary' : 'secondary'}
      isPending={spec.isPending}
      isDisabled={spec.isDisabled}
      aria-expanded={spec.isExpanded}
      onPress={spec.onPress}
    >
      {spec.icon}
      {spec.label}
    </ChatButton>
  );
}

/**
 * The review the 協作 page offers, as the conversation's buttons: 驗收通過 first, then 送回修改,
 * or 換人做 for a waiting task; their dialogs are the page's own. A paused or failed task is
 * handed on from the 協作 page, so the card's own steps keep the lead.
 */
export function ReviewButtons({ job }: { job: TeamJob }) {
  const review = useReviewActions(job);
  return (
    <>
      {review.accept && <SpecButton spec={review.accept} isPrimary />}
      {review.sendBack && <SpecButton spec={review.sendBack} isPrimary={false} />}
      {review.reassign && isWaiting(job.state) && (
        <SpecButton spec={review.reassign} isPrimary={false} />
      )}
      {review.dialogs}
    </>
  );
}
