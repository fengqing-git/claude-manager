import type { InstanceId, InstanceView, MailboxRenewal } from '@/ipc/types';

/** A running account whose seat's mailbox is due for renewal. */
export type DueView = InstanceView & { status: { renewal: MailboxRenewal } };

const MINUTE = 60_000;

function isRunning(view: InstanceView): boolean {
  return view.status.state.kind === 'running';
}

/** The accounts the reminder is about: running, with a renewal due. */
export function dueViews(views: readonly InstanceView[]): DueView[] {
  return views.filter((view): view is DueView => isRunning(view) && !!view.status.renewal);
}

/** Snoozes are per seat: two accounts on one mailbox are one reminder. */
function seatOf(view: DueView): string {
  return view.status.renewal.email.toLowerCase();
}

/**
 * When the reminder is due. It shows at once when an account starts running or its renewal
 * first appears while it runs, even if snoozed; closing it snoozes each seat shown for its
 * `intervalMinutes`. Kept in memory only: a new launch reminds again.
 */
export class RenewalSchedule {
  private readonly snoozedUntil = new Map<string, number>();
  /** Accounts that just started running, or whose renewal just appeared. */
  private readonly fresh = new Set<InstanceId>();
  private readonly seen = new Map<InstanceId, { isRunning: boolean; isDue: boolean }>();

  /** Notes what changed since the last look. */
  observe(views: readonly InstanceView[]): void {
    const present = new Set<InstanceId>();
    for (const view of views) {
      const id = view.instance.id;
      present.add(id);
      const running = isRunning(view);
      const due = !!view.status.renewal;
      const before = this.seen.get(id);
      if (running && due && !(before?.isRunning && before.isDue)) this.fresh.add(id);
      if (!running || !due) this.fresh.delete(id);
      this.seen.set(id, { isRunning: running, isDue: due });
    }
    for (const id of [...this.seen.keys()]) {
      if (!present.has(id)) {
        this.seen.delete(id);
        this.fresh.delete(id);
      }
    }
  }

  isDue(views: readonly InstanceView[], now: number): boolean {
    return dueViews(views).some(
      (view) =>
        this.fresh.has(view.instance.id) || (this.snoozedUntil.get(seatOf(view)) ?? 0) <= now,
    );
  }

  /** When the earliest snooze of an account still due ends; `null` when none will. */
  nextWake(views: readonly InstanceView[], now: number): number | null {
    let next: number | null = null;
    for (const view of dueViews(views)) {
      const until = this.snoozedUntil.get(seatOf(view));
      if (until !== undefined && until > now && (next === null || until < next)) next = until;
    }
    return next;
  }

  /** The reminder about `shown` was closed. */
  snooze(shown: readonly DueView[], now: number): void {
    for (const view of shown) {
      this.snoozedUntil.set(seatOf(view), now + view.status.renewal.intervalMinutes * MINUTE);
      this.fresh.delete(view.instance.id);
    }
  }
}
