import { CircleAlert, CircleCheck, ClipboardCheck, Info, TriangleAlert, X } from 'lucide-react';
import {
  type CSSProperties,
  type ReactNode,
  useEffect,
  useLayoutEffect,
  useRef,
  useSyncExternalStore,
} from 'react';
import {
  UNSTABLE_Toast as AriaToast,
  UNSTABLE_ToastRegion as AriaToastRegion,
  type QueuedToast,
  Text,
  UNSTABLE_ToastContent as ToastContent,
  UNSTABLE_ToastQueue as ToastQueue,
} from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { canAnimate, motionDuration, motionEasing, motionScale } from '@/lib/motion/tokens';
import { onSomebodyThere } from '@/lib/somebodyThere';
import { Button, type ButtonVariant } from './Button';
import styles from './Toast.module.css';
import { leaveToasts, remembersFocus } from './toastFocus';
import { useToastFoot } from './toastFoot';

interface ToastAnswer {
  label: string;
  onAction: () => void;
}

export interface ToastMessage {
  title: string;
  description?: string;
  /** `review`: work handed in that waits for a review, in its own violet. */
  tone?: 'neutral' | 'success' | 'warn' | 'error' | 'review';
  action?: ToastAnswer;
  /**
   * The quiet other answer, which makes the toast a question: it waits for either of the two, in
   * a row under the words, and has no cross, as this is how it is put away.
   */
  decline?: ToastAnswer;
  /** Out of sight for now, where it stands: something else has the window. */
  isAside?: boolean;
  /** Stands above the message box, as a question does: the box is what the person goes on with. */
  leavesBoxFree?: boolean;
  /**
   * Its time runs only once somebody is at the window: what it tells of took minutes, and the
   * person went on elsewhere meanwhile.
   */
  waitsForSomebody?: boolean;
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

/** The three newest. A question keeps a place among them, however many come while it waits. */
function inSight(toasts: QueuedToast<ToastMessage>[]): QueuedToast<ToastMessage>[] {
  const newest = toasts.slice(0, 3);
  const question = toasts.slice(3).find((toast) => toast.content.decline);
  return question ? [...newest.slice(0, 2), question] : newest;
}

export const toastQueue: LeavingToastQueue<ToastMessage> = new LeavingToastQueue<ToastMessage>({
  // With no maximum set, all there are count as visible until this has chosen.
  wrapUpdate: (tell) => {
    toastQueue.visibleToasts = inSight(toastQueue.visibleToasts);
    tell();
  },
});

/** What toasts say by now, by their key, where that is not what they were shown with. */
const amended = new Map<string, ToastMessage>();
const amendedListeners = new Set<() => void>();

function onAmended(listener: () => void): () => void {
  amendedListeners.add(listener);
  return () => amendedListeners.delete(listener);
}

const messageOf = (toast: QueuedToast<ToastMessage>) => amended.get(toast.key) ?? toast.content;

/**
 * Shows a brief notification in the bottom-right corner; a question stays until it is answered.
 * `onClose` hears when it goes, however it goes: its time is up, it is closed, or its button
 * pressed.
 */
export function showToast(
  message: ToastMessage,
  options: { timeout?: number; onClose?: () => void } = {},
): string {
  // Toasts with a button stay longer so there is time to reach it.
  const timeout = options.timeout ?? (message.decline ? 0 : message.action ? 9000 : 5000);
  // The same words again take the place of the one showing instead of piling up under it.
  for (const shown of toastQueue.visibleToasts) {
    if (isSame(messageOf(shown), message)) toastQueue.replace(shown.key);
  }
  const key = toastQueue.add(message, {
    timeout,
    onClose: () => {
      amended.delete(key);
      options.onClose?.();
    },
  });
  return key;
}

/** Gives a toast that is still there other words: it stays where it is, as does its time. */
export function amendToast(key: string, message: ToastMessage): void {
  amended.set(key, message);
  for (const listener of amendedListeners) listener();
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
 * jumping. Its place is measured from the stack's foot, which stays put as the window resizes.
 */
function Settling({ id, children }: { id: string; children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  const placed = useRef<number | null>(null);
  useLayoutEffect(() => {
    const element = ref.current;
    const region = element?.closest('[data-toast-region]');
    if (!canAnimate(element) || !region) return;
    const edges = region.getBoundingClientRect();
    const box = element.getBoundingClientRect();
    const offset = edges.bottom - box.bottom;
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

/** Holds back a toast's time, which starts as the toast shows, until somebody is there. */
function useWaitForSomebody({ timer, content }: QueuedToast<ToastMessage>): void {
  const waits = content.waitsForSomebody === true;
  useEffect(() => {
    if (!waits || !timer) return;
    timer.pause();
    return onSomebodyThere(() => {
      const region = document.querySelector('[data-toast-region]');
      // Under the pointer or with the keyboard in it, the stack starts every clock as that leaves.
      const isHeld = region?.matches(':hover') || region?.contains(document.activeElement);
      if (!isHeld) timer.resume();
    });
  }, [timer, waits]);
}

function MessageToast({ toast }: { toast: QueuedToast<ToastMessage> }) {
  const { t } = useTranslation();
  useWaitForSomebody(toast);
  const message = useSyncExternalStore(onAmended, () => messageOf(toast));
  const { title, description, tone = 'neutral', action, decline, isAside } = message;
  const button = (answer: ToastAnswer, variant?: ButtonVariant) => (
    <Button
      size="small"
      variant={variant}
      onPress={() => {
        // First: what the answer opens gives the focus back where it finds it.
        leaveToasts();
        answer.onAction();
        toastQueue.close(toast.key);
      }}
    >
      {answer.label}
    </Button>
  );
  return (
    <AriaToast
      toast={toast}
      className={styles.toast}
      data-tone={tone}
      data-question={decline ? '' : undefined}
      data-aside={isAside || undefined}
    >
      <span className={styles.icon} aria-hidden="true">
        {icons[tone]}
      </span>
      {/* A question waits, so it need not cut in on what a screen reader is saying. */}
      <ToastContent className={styles.content} aria-live={decline ? 'polite' : undefined}>
        <Text slot="title" className={styles.title}>
          {title}
        </Text>
        {description && (
          <Text slot="description" className={styles.description}>
            {description}
          </Text>
        )}
      </ToastContent>
      {decline ? (
        <div className={styles.answers}>
          {button(decline, 'plain')}
          {action && button(action, 'primary')}
        </div>
      ) : (
        <>
          {action && button(action)}
          <Button
            slot="close"
            variant="plain"
            size="small"
            icon={<X />}
            aria-label={t('common.dismiss')}
            className={styles.close}
          />
        </>
      )}
    </AriaToast>
  );
}

const onQueue = (listener: () => void) => toastQueue.subscribe(listener);
const onScreen = () => toastQueue.visibleToasts;

export function ToastRegion() {
  const { t } = useTranslation();
  const shown = useSyncExternalStore(onQueue, onScreen);
  const foot = useToastFoot();
  const isAboveBox = shown.some((toast) => {
    const { decline, leavesBoxFree } = messageOf(toast);
    return decline || leavesBoxFree;
  });
  return (
    <AriaToastRegion
      ref={remembersFocus}
      data-toast-region
      queue={toastQueue}
      className={styles.region}
      style={isAboveBox ? ({ '--_foot': `${foot}px` } as CSSProperties) : undefined}
      aria-label={t('common.notifications')}
    >
      {({ toast }) => (
        <Settling id={toast.key}>
          <MessageToast toast={toast} />
        </Settling>
      )}
    </AriaToastRegion>
  );
}
