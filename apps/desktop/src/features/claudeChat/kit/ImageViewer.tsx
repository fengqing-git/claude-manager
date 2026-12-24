import {
  ChevronLeft,
  ChevronRight,
  Copy,
  Download,
  ImageOff,
  Maximize,
  Minus,
  Plus,
  X,
} from 'lucide-react';
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { Button, Dialog, Modal, ModalOverlay } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useLinkedWindow } from '@/features/linkedWindow/linkedWindow';
import { useHost } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { isWindows, shortcutLabel } from '@/lib/platform';
import { showToast } from '@/ui/Toast';
import { ChatTooltip } from './ChatTooltip';
import styles from './ImageViewer.module.css';
import { ICON } from './icons';
import { imageBlob, imageFileName } from './imageBlobs';
import { pngBytes } from './imagePng';
import {
  clampView,
  clampZoom,
  fitZoom,
  type ImageView,
  isAtFit,
  type Size,
  stepZoom,
  wheelZoom,
  zoomAt,
} from './imageView';

const DRAG_SLOP_PX = 4;

export interface ImageViewerProps {
  images: readonly string[];
  /** A line under each image, such as what a screenshot shows; plain text, `null` for none. */
  captions?: readonly (string | null)[];
  index: number;
  onIndexChange: (index: number) => void;
  onClose: () => void;
}

function ToolButton({
  label,
  keys,
  children,
  onPress,
  isDisabled,
}: {
  label: string;
  keys?: string;
  children: React.ReactNode;
  onPress: () => void;
  isDisabled?: boolean;
}) {
  return (
    <ChatTooltip content={label} keys={keys} placement="bottom">
      <Button
        className={styles.tool}
        aria-label={label}
        onPress={onPress}
        isDisabled={isDisabled ?? false}
      >
        {children}
      </Button>
    </ChatTooltip>
  );
}

/** ⌘C (Ctrl+C) pressed once; with words selected it copies those, as everywhere. */
function isCopyShortcut(event: KeyboardEvent): boolean {
  const isPlain = !event.shiftKey && !event.altKey && !event.repeat;
  const isC = (event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'c';
  return isPlain && isC && (window.getSelection()?.isCollapsed ?? true);
}

/** One image at any size: fits the window at first, then wheel or buttons to zoom, drag to look around. */
export function ImageViewer({ images, captions, index, onIndexChange, onClose }: ImageViewerProps) {
  const { t } = useTranslation();
  const host = useHost();
  const isLinked = useLinkedWindow() !== null;
  const url = images[index] ?? '';
  const caption = captions?.[index]?.trim() || null;
  const stage = useRef<HTMLDivElement>(null);
  const [stageSize, setStageSize] = useState<Size>({ width: 0, height: 0 });
  const [natural, setNatural] = useState<Size | null>(null);
  const [isBroken, setIsBroken] = useState(false);
  // Null while the image fits the window, so it keeps fitting as the window changes.
  const [view, setView] = useState<ImageView | null>(null);
  const [isEased, setIsEased] = useState(false);
  const [isDragging, setIsDragging] = useState(false);
  const [isSaving, setIsSaving] = useState(false);
  const [isCopying, setIsCopying] = useState(false);
  const drag = useRef<{
    x: number;
    y: number;
    from: ImageView;
    moved: boolean;
    /** Taken at the press: with the pointer captured, the release always lands on the stage. */
    isOnBackdrop: boolean;
  } | null>(null);

  const fit = natural ? fitZoom(natural, stageSize) : 1;
  const shown: ImageView = view ?? { zoom: fit, x: 0, y: 0 };
  const canPan = natural !== null && !isAtFit(shown.zoom, natural, stageSize);

  useLayoutEffect(() => {
    const element = stage.current;
    if (!element) return;
    const measure = () =>
      setStageSize({ width: element.clientWidth, height: element.clientHeight });
    measure();
    if (typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  // biome-ignore lint/correctness/useExhaustiveDependencies: another image starts over.
  useEffect(() => {
    setNatural(null);
    setIsBroken(false);
    setView(null);
    setIsEased(false);
  }, [url]);

  /** Goes to a zoom on purpose, not along with the pointer, so it eases there. */
  const goTo = useCallback(
    (zoom: number) => {
      if (!natural) return;
      setIsEased(true);
      const next = clampZoom(zoom, natural, stageSize);
      setView(
        isAtFit(next, natural, stageSize)
          ? null
          : clampView({ zoom: next, x: shown.x, y: shown.y }, natural, stageSize),
      );
    },
    [natural, stageSize, shown.x, shown.y],
  );

  const pointFromCenter = useCallback((clientX: number, clientY: number) => {
    const box = stage.current?.getBoundingClientRect();
    return box
      ? { x: clientX - box.left - box.width / 2, y: clientY - box.top - box.height / 2 }
      : { x: 0, y: 0 };
  }, []);

  // Not React's listeners: those are passive here, and the page must not take the gesture too.
  useEffect(() => {
    const element = stage.current;
    if (!element || !natural) return;
    const zoomTo = (zoom: number, clientX: number, clientY: number) => {
      setIsEased(false);
      setView((current) => {
        const from = current ?? { zoom: fitZoom(natural, stageSize), x: 0, y: 0 };
        const next = zoomAt(from, zoom, pointFromCenter(clientX, clientY), natural, stageSize);
        return isAtFit(next.zoom, natural, stageSize) ? null : next;
      });
    };
    const onWheel = (event: WheelEvent) => {
      event.preventDefault();
      const current = view?.zoom ?? fitZoom(natural, stageSize);
      zoomTo(wheelZoom(current, event.deltaY, event.ctrlKey), event.clientX, event.clientY);
    };
    // Safari's own pinch event; the scale is measured from where the pinch began.
    let pinchFrom = 1;
    const onGestureStart = (event: Event) => {
      event.preventDefault();
      pinchFrom = view?.zoom ?? fitZoom(natural, stageSize);
    };
    const onGestureChange = (event: Event) => {
      event.preventDefault();
      const { scale, clientX, clientY } = event as Event & {
        scale: number;
        clientX: number;
        clientY: number;
      };
      zoomTo(pinchFrom * scale, clientX, clientY);
    };
    element.addEventListener('wheel', onWheel, { passive: false });
    element.addEventListener('gesturestart', onGestureStart);
    element.addEventListener('gesturechange', onGestureChange);
    return () => {
      element.removeEventListener('wheel', onWheel);
      element.removeEventListener('gesturestart', onGestureStart);
      element.removeEventListener('gesturechange', onGestureChange);
    };
  }, [natural, stageSize, view?.zoom, pointFromCenter]);

  // Words still selected behind the picture are out of sight: ⌘C is not about those.
  useEffect(() => window.getSelection()?.removeAllRanges(), []);

  const copy = async () => {
    if (isCopying) return;
    const blob = imageBlob(url);
    setIsCopying(true);
    try {
      if (!blob) throw new Error('no image data');
      const png = await pngBytes(blob);
      if (png) {
        await host.copyImage(png);
        showToast({ title: t('chat.image.copied'), tone: 'success' });
      } else {
        showToast({ title: t('chat.image.copyTooLarge'), tone: 'warn' });
      }
    } catch (error) {
      const isTooLarge = toApiError(error).params?.reason === 'tooLarge';
      showToast({
        title: t(isTooLarge ? 'chat.image.copyTooLarge' : 'chat.image.copyFailed'),
        tone: 'warn',
      });
    } finally {
      setIsCopying(false);
    }
  };

  const save = async () => {
    const blob = imageBlob(url);
    setIsSaving(true);
    try {
      if (!blob) throw new Error('no image data');
      const data = new Uint8Array(await blob.arrayBuffer());
      const path = await host.saveImage(imageFileName(blob.type, new Date()), data);
      if (path) {
        showToast({
          title: t('chat.image.saved'),
          tone: 'success',
          // A window that shows another computer saves on this one, but may not open Finder.
          ...(isLinked
            ? {}
            : {
                action: {
                  label: t(isWindows() ? 'common.windows.showInFinder' : 'common.showInFinder'),
                  onAction: () => void host.revealInFinder(path),
                },
              }),
        });
      }
    } catch {
      showToast({ title: t('chat.image.saveFailed'), tone: 'warn' });
    } finally {
      setIsSaving(false);
    }
  };

  const hasPrevious = index > 0;
  const hasNext = index < images.length - 1;

  const onKey = useRef<(event: KeyboardEvent) => void>(() => {});
  onKey.current = (event) => {
    const hasCommand = event.metaKey || event.ctrlKey;
    let isHandled = true;
    if (hasCommand && event.key.toLowerCase() === 's') void save();
    else if (isCopyShortcut(event) && !isBroken) void copy();
    else if (hasCommand) isHandled = false;
    else if (event.key === '+' || event.key === '=') goTo(stepZoom(shown.zoom, 1));
    else if (event.key === '-') goTo(stepZoom(shown.zoom, -1));
    else if (event.key === '0') goTo(fit);
    else if (event.key === '1') goTo(1);
    else if (event.key === 'ArrowLeft' && hasPrevious) onIndexChange(index - 1);
    else if (event.key === 'ArrowRight' && hasNext) onIndexChange(index + 1);
    else isHandled = false;
    if (isHandled) event.preventDefault();
  };

  // The viewer is modal, so the keys are its own wherever focus sits inside it.
  useEffect(() => {
    const listener = (event: KeyboardEvent) => onKey.current(event);
    window.addEventListener('keydown', listener);
    return () => window.removeEventListener('keydown', listener);
  }, []);

  const onPointerDown = (event: React.PointerEvent) => {
    if (event.button !== 0) return;
    drag.current = {
      x: event.clientX,
      y: event.clientY,
      from: shown,
      moved: false,
      isOnBackdrop: event.target === stage.current,
    };
    event.currentTarget.setPointerCapture?.(event.pointerId);
  };

  const onPointerMove = (event: React.PointerEvent) => {
    const current = drag.current;
    if (!current || !natural) return;
    const dx = event.clientX - current.x;
    const dy = event.clientY - current.y;
    if (!current.moved && Math.hypot(dx, dy) < DRAG_SLOP_PX) return;
    current.moved = true;
    if (!canPan) return;
    setIsDragging(true);
    setIsEased(false);
    setView(
      clampView(
        { zoom: current.from.zoom, x: current.from.x + dx, y: current.from.y + dy },
        natural,
        stageSize,
      ),
    );
  };

  const onPointerUp = () => {
    const current = drag.current;
    drag.current = null;
    setIsDragging(false);
    // A plain click beside the image closes the viewer, like one on a photo's backdrop.
    if (current && !current.moved && current.isOnBackdrop) onClose();
  };

  const onDoubleClick = (event: React.MouseEvent) => {
    if (!natural) return;
    setIsEased(true);
    if (canPan) {
      setView(null);
      return;
    }
    const target = fit < 1 ? 1 : 2;
    setView(
      zoomAt(
        { zoom: fit, x: 0, y: 0 },
        target,
        pointFromCenter(event.clientX, event.clientY),
        natural,
        stageSize,
      ),
    );
  };

  const percent = Math.round(shown.zoom * 100);
  return (
    <ModalOverlay
      isOpen
      isDismissable={false}
      onOpenChange={(isOpen) => {
        if (!isOpen) onClose();
      }}
      className={styles.overlay}
    >
      <Modal className={styles.modal}>
        <Dialog className={styles.dialog} aria-label={t('chat.image.viewer')}>
          <div className={styles.frame}>
            {/* biome-ignore lint/a11y/noStaticElementInteractions: a pointer surface; the toolbar and keys offer the same. */}
            <div
              ref={stage}
              className={styles.stage}
              data-can-pan={canPan || undefined}
              data-dragging={isDragging || undefined}
              onPointerDown={onPointerDown}
              onPointerMove={onPointerMove}
              onPointerUp={onPointerUp}
              onPointerCancel={onPointerUp}
              onDoubleClick={onDoubleClick}
            >
              <img
                key={url}
                src={url}
                alt=""
                draggable={false}
                className={styles.image}
                data-eased={isEased || undefined}
                data-ready={natural !== null || undefined}
                style={
                  natural
                    ? {
                        width: natural.width,
                        height: natural.height,
                        marginLeft: -natural.width / 2,
                        marginTop: -natural.height / 2,
                        transform: `translate3d(${shown.x}px, ${shown.y}px, 0) scale(${shown.zoom})`,
                      }
                    : undefined
                }
                onLoad={(event) =>
                  setNatural({
                    width: event.currentTarget.naturalWidth,
                    height: event.currentTarget.naturalHeight,
                  })
                }
                onError={() => setIsBroken(true)}
              />
            </div>
            {isBroken && (
              <div className={styles.broken} role="alert">
                <ImageOff size={28} strokeWidth={1.25} aria-hidden="true" />
                <p>{t('chat.image.broken')}</p>
              </div>
            )}
            <div className={styles.toolbar}>
              {images.length > 1 && (
                <>
                  <span className={styles.count}>
                    {t('chat.image.count', { current: index + 1, total: images.length })}
                  </span>
                  <span className={styles.divider} />
                </>
              )}
              {!isBroken && (
                <>
                  <ToolButton
                    label={t('chat.image.zoomOut')}
                    keys="-"
                    isDisabled={!natural || shown.zoom <= fit + 0.001}
                    onPress={() => goTo(stepZoom(shown.zoom, -1))}
                  >
                    <Minus {...ICON} />
                  </ToolButton>
                  <ChatTooltip content={t('chat.image.actualSize')} keys="1" placement="bottom">
                    <Button
                      className={styles.percent}
                      aria-label={t('chat.image.actualSize')}
                      onPress={() => goTo(1)}
                    >
                      {percent}%
                    </Button>
                  </ChatTooltip>
                  <ToolButton
                    label={t('chat.image.zoomIn')}
                    keys="+"
                    isDisabled={!natural}
                    onPress={() => goTo(stepZoom(shown.zoom, 1))}
                  >
                    <Plus {...ICON} />
                  </ToolButton>
                  <ToolButton
                    label={t('chat.image.fit')}
                    keys="0"
                    isDisabled={!canPan}
                    onPress={() => goTo(fit)}
                  >
                    <Maximize {...ICON} />
                  </ToolButton>
                  <span className={styles.divider} />
                  <ToolButton
                    label={t('chat.image.copy')}
                    keys={shortcutLabel('⌘C')}
                    isDisabled={isCopying}
                    onPress={() => void copy()}
                  >
                    <Copy {...ICON} />
                  </ToolButton>
                </>
              )}
              <ToolButton
                label={t('chat.image.download')}
                keys={shortcutLabel('⌘S')}
                isDisabled={isSaving}
                onPress={() => void save()}
              >
                <Download {...ICON} />
              </ToolButton>
              <ToolButton label={t('chat.image.close')} keys="Esc" onPress={onClose}>
                <X {...ICON} />
              </ToolButton>
            </div>
            {caption && (
              <p key={index} className={styles.caption}>
                {caption}
              </p>
            )}
            {hasPrevious && (
              <Button
                className={styles.side}
                data-side="left"
                aria-label={t('chat.image.previous')}
                onPress={() => onIndexChange(index - 1)}
              >
                <ChevronLeft size={20} strokeWidth={1.5} aria-hidden="true" />
              </Button>
            )}
            {hasNext && (
              <Button
                className={styles.side}
                data-side="right"
                aria-label={t('chat.image.next')}
                onPress={() => onIndexChange(index + 1)}
              >
                <ChevronRight size={20} strokeWidth={1.5} aria-hidden="true" />
              </Button>
            )}
          </div>
        </Dialog>
      </Modal>
    </ModalOverlay>
  );
}
