import { CircleAlert, CircleCheck, ClipboardCheck, Info, TriangleAlert, X } from 'lucide-react';
import { type ReactNode, useLayoutEffect, useRef } from 'react';
import {
  UNSTABLE_Toast as AriaToast,
  UNSTABLE_ToastRegion as AriaToastRegion,
  Text,
  UNSTABLE_ToastContent as ToastContent,
  UNSTABLE_ToastQueue as ToastQueue,
} from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { canAnimate, motionDuration, motionEasing, motionScale } from '@/lib/motion/tokens';
import { Button } from './Button';
import styles from './Toast.module.css';

export interface ToastMessage {
  title: string;
  description?: string;
  /** `review`: work handed in that waits for a review, in its own violet. */
  tone?: 'neutral' | 'success' | 'warn' | 'error' | 'review';
  action?: { label: string; onAction: () => void };
}

/** A queue whose toasts slide out toward the window's edge before they are gone. */
export class LeavingToastQueue<T> extends ToastQueue<T> {
  override close(key: string): void {
    const element = document.querySelector(`[data-toast-key="${CSS.escape(key)}"]`);
    if (!canAnimate(element)) {
      super.close(key);
      return;
    }
    if (element.dataset.leaving !== undefined) return;
    element.dataset.leaving = '';
    // On its way out it can no longer be reached, by the keyboard or the pointer. Focus in it
    // steps back to the stack, which hands it on once the toast is gone.
    if (element.contains(document.activeElement)) {
      element.closest<HTMLElement>('[data-toast-region]')?.focus({ preventScroll: true });
    }
    element.inert = true;
    const scale = motionScale();
    const duration = scale === 0 ? motionDuration('fade') : motionDuration('short');
    element.animate(
      [
        { opacity: 1, transform: 'none' },
        { opacity: 0, transform: `translateX(${24 * scale}px) scale(${1 - 0.04 * scale})` },
      ],
      { duration, easing: motionEasing('ease-in'), fill: 'forwards' },
    );
    // A timer, not the animation's end: a hidden window's timeline may not run.
    setTimeout(() => super.close(key), duration);
  }

  /** Gone at once: another toast with the same words takes its place. */
  replace(key: string): void {
    super.close(key);
  }
}

export const toastQueue = new LeavingToastQueue<ToastMessage>({ maxVisibleToasts: 3 });

/**
 * Shows a brief notification in the bottom-right corner. `onClose` hears when it goes, however it
 * goes: its time is up, it is closed, or its button pressed.
 */
export function showToast(
  message: ToastMessage,
  options: { timeout?: number; onClose?: () => void } = {},
): string {
  // Toasts with a button stay longer so there is time to reach it.
  const timeout = options.timeout ?? (message.action ? 9000 : 5000);
  // The same words again take the place of the one showing instead of piling up under it.
  for (const shown of toastQueue.visibleToasts) {
    if (isSame(shown.content, message)) toastQueue.replace(shown.key);
  }
  return toastQueue.add(message, { timeout, onClose: options.onClose });
}

function isSame(a: ToastMessage, b: ToastMessage): boolean {
  return (
    a.title === b.title &&
    a.description === b.description &&
    (a.tone ?? 'neutral') === (b.tone ?? 'neutral') &&
    a.action?.label === b.action?.label
  );
}

/**
 * A toast that glides to its new place when one above or below it comes or goes, instead of
 * jumping. Its place is measured from the edge the stack grows from (`from`, its foot unless
 * said otherwise), which stays put as the window resizes.
 */
export function Settling({
  id,
  from = 'bottom',
  children,
}: {
  id: string;
  from?: 'top' | 'bottom';
  children: ReactNode;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const placed = useRef<number | null>(null);
  useLayoutEffect(() => {
    const element = ref.current;
    const region = element?.closest('[data-toast-region]');
    if (!canAnimate(element) || !region) return;
    const edges = region.getBoundingClientRect();
    const box = element.getBoundingClientRect();
    const offset = from === 'top' ? edges.top - box.top : edges.bottom - box.bottom;
    const before = placed.current;
    placed.current = offset;
    const scale = motionScale();
    if (before === null || Math.abs(before - offset) < 0.5 || scale === 0) return;
    element.animate([{ transform: `translateY(${offset - before}px)` }, { transform: 'none' }], {
      duration: motionDuration('panel'),
      easing: motionEasing('ease-out'),
      composite: 'add',
    });
  });
  return (
    <div ref={ref} className={styles.settling} data-toast-key={id}>
      {children}
    </div>
  );
}

const icons = {
  neutral: <Info />,
  success: <CircleCheck />,
  warn: <TriangleAlert />,
  error: <CircleAlert />,
  review: <ClipboardCheck />,
};

export function ToastRegion() {
  const { t } = useTranslation();
  return (
    <AriaToastRegion
      data-toast-region
      queue={toastQueue}
      className={styles.region}
      aria-label={t('common.notifications')}
    >
      {({ toast }) => {
        const { title, description, tone = 'neutral', action } = toast.content;
        return (
          <Settling id={toast.key}>
            <AriaToast toast={toast} className={styles.toast} data-tone={tone}>
              <span className={styles.icon} aria-hidden="true">
                {icons[tone]}
              </span>
              <ToastContent className={styles.content}>
                <Text slot="title" className={styles.title}>
                  {title}
                </Text>
                {description && (
                  <Text slot="description" className={styles.description}>
                    {description}
                  </Text>
                )}
              </ToastContent>
              {action && (
                <Button
                  size="small"
                  onPress={() => {
                    action.onAction();
                    toastQueue.close(toast.key);
                  }}
                >
                  {action.label}
                </Button>
              )}
              <Button
                slot="close"
                variant="plain"
                size="small"
                icon={<X />}
                aria-label={t('common.dismiss')}
                className={styles.close}
              />
            </AriaToast>
          </Settling>
        );
      }}
    </AriaToastRegion>
  );
}
