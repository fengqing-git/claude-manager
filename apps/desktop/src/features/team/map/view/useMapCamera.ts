import { type RefObject, useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { isWindows } from '@/lib/platform';
import type { Box, Point } from '../layout/geometry';
import { clampAspect, DEFAULT_ASPECT } from '../layout/orbitLayout';
import type { Pose } from '../layout/scene';
import {
  CAMERA,
  cameraPose,
  fitView,
  type Insets,
  toScreen,
  type Viewport,
  zoomAbout,
} from '../motion/camera';
import type { MotionField } from '../motion/MotionField';
import { paintCamera } from './paint';

/** Room left for the controls over the map's corners. */
const INSETS: Insets = { top: 60, right: 28, bottom: 60, left: 28 };
export const ZOOM_STEP = 1.25;
/** Below this zoom running tasks' titles and goals' counts give way; above the next, back. */
const FAR_ZOOM = 0.7;
const NEAR_ZOOM = 0.75;
/** Goal titles grow at most this much when zoomed out, which their room allows. */
const TITLE_BOOST_MAX = 1.3;

const boxKey = (box: Box) => [box.left, box.top, box.right, box.bottom].map(Math.round).join(',');

export interface MapCamera {
  svgWorld: RefObject<SVGGElement | null>;
  htmlWorld: RefObject<HTMLDivElement | null>;
  view: () => Pose;
  fit: () => void;
  zoomBy: (factor: number) => void;
  /** The hand moves the view: it stops following what the map shows. */
  moveTo: (view: Pose) => void;
  /** Brings a point of the map into view, as the keyboard moves to it. */
  reveal: (point: Point) => void;
  /** The map's size on screen, as last measured. */
  viewport: () => Viewport;
}

/**
 * The view over the map: fitted on first show and whenever what is shown changes, until the
 * person pans or zooms; pinch, ⌘/Ctrl and scroll (and the wheel on Windows) zoom about the
 * pointer, a two-finger scroll pans.
 */
export function useMapCamera(
  field: MotionField,
  canvas: RefObject<HTMLElement | null>,
  box: Box,
  /** Changes when the map should be fitted again whatever the person did: another account, a goal opened or closed. */
  fitKey: string,
  /** The hand moved the view (drag, wheel, pinch): what was under the pointer may not be. */
  onHandMove?: () => void,
): MapCamera {
  const svgWorld = useRef<SVGGElement | null>(null);
  const htmlWorld = useRef<HTMLDivElement | null>(null);
  const viewport = useRef<Viewport>({ width: 0, height: 0 });
  const isFollowing = useRef(true);
  const hasView = useRef(false);
  const boxRef = useRef(box);
  boxRef.current = box;
  const fitKeyRef = useRef(fitKey);
  fitKeyRef.current = fitKey;
  const handMoved = useRef(onHandMove);
  handMoved.current = onHandMove;

  const view = useCallback(() => field.pose(CAMERA) ?? cameraPose(0, 0, 1), [field]);

  const fitNow = useCallback(
    (animate: boolean) => {
      const next = fitView(boxRef.current, viewport.current, INSETS, fitKeyRef.current !== '');
      if (animate && hasView.current) field.ease(CAMERA, next);
      else field.jump(CAMERA, next);
      hasView.current = true;
      isFollowing.current = true;
    },
    [field],
  );

  // Zoomed out, the map keeps only what reads at a glance (`data-far`), and its titles grow a
  // little so they still read (`--map-title-boost`); both follow the view as it moves.
  useEffect(() => {
    let isFar: boolean | null = null;
    let boost = 0;
    return field.paint(CAMERA, (pose) => {
      paintCamera(svgWorld.current, htmlWorld.current, pose);
      const element = canvas.current;
      if (!element) return;
      const far = isFar ? pose.scale < NEAR_ZOOM : pose.scale < FAR_ZOOM;
      if (far !== isFar) {
        isFar = far;
        element.toggleAttribute('data-far', far);
      }
      const nextBoost =
        Math.round(Math.min(TITLE_BOOST_MAX, Math.max(1, 0.75 / pose.scale)) * 50) / 50;
      if (nextBoost !== boost) {
        boost = nextBoost;
        element.style.setProperty('--map-title-boost', String(boost));
      }
    });
  }, [field, canvas]);

  useLayoutEffect(() => {
    const element = canvas.current;
    if (!element) return;
    const measure = () => {
      const { width, height } = element.getBoundingClientRect();
      const changed =
        Math.abs(width - viewport.current.width) > 0.5 ||
        Math.abs(height - viewport.current.height) > 0.5;
      viewport.current = { width, height };
      return changed;
    };
    measure();
    const observer = new ResizeObserver(() => {
      if (measure() && isFollowing.current) fitNow(false);
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, [canvas, fitNow]);

  const shownKey = boxKey(box);
  const lastFitKey = useRef<string | null>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: what is shown changed: fit it again
  useLayoutEffect(() => {
    const isNewView = lastFitKey.current !== fitKey;
    lastFitKey.current = fitKey;
    if (isNewView || isFollowing.current) fitNow(true);
  }, [shownKey, fitKey, fitNow]);

  const moveTo = useCallback(
    (next: Pose) => {
      isFollowing.current = false;
      field.jump(CAMERA, next);
      handMoved.current?.();
    },
    [field],
  );

  const zoomAt = useCallback(
    (factor: number, at: Point, animate: boolean) => {
      const next = zoomAbout(field.target(CAMERA) ?? view(), factor, at);
      isFollowing.current = false;
      if (animate) field.ease(CAMERA, next);
      else field.jump(CAMERA, next);
      handMoved.current?.();
    },
    [field, view],
  );

  const zoomBy = useCallback(
    (factor: number) =>
      zoomAt(factor, { x: viewport.current.width / 2, y: viewport.current.height / 2 }, true),
    [zoomAt],
  );

  useEffect(() => {
    const element = canvas.current;
    if (!element) return;
    const local = (event: { clientX: number; clientY: number }) => {
      const rect = element.getBoundingClientRect();
      return { x: event.clientX - rect.left, y: event.clientY - rect.top };
    };
    // While WebKit reports a pinch as gestures, the ctrl-wheel it may send too is the same pinch.
    let isGesturing = false;
    const onWheel = (event: WheelEvent) => {
      event.preventDefault();
      const lines = event.deltaMode === 1 ? 16 : 1;
      const isZoom = event.ctrlKey || event.metaKey || isWindows();
      if (isZoom && isGesturing) return;
      if (isZoom) {
        zoomAt(Math.exp(-event.deltaY * lines * 0.0024), local(event), false);
        return;
      }
      const current = view();
      moveTo(
        cameraPose(
          current.x - event.deltaX * lines,
          current.y - event.deltaY * lines,
          current.scale,
        ),
      );
    };
    // WebKit's own pinch, which arrives as gestures rather than as wheel events.
    let gestureStart = 1;
    const onGestureStart = (event: Event) => {
      event.preventDefault();
      isGesturing = true;
      gestureStart = view().scale;
    };
    const onGestureEnd = (event: Event) => {
      event.preventDefault();
      isGesturing = false;
    };
    const onGestureChange = (event: Event) => {
      event.preventDefault();
      const gesture = event as Event & { scale: number; clientX: number; clientY: number };
      const current = view();
      zoomAt((gestureStart * gesture.scale) / current.scale, local(gesture), false);
    };
    element.addEventListener('wheel', onWheel, { passive: false });
    element.addEventListener('gesturestart', onGestureStart);
    element.addEventListener('gesturechange', onGestureChange);
    element.addEventListener('gestureend', onGestureEnd);
    return () => {
      element.removeEventListener('wheel', onWheel);
      element.removeEventListener('gesturestart', onGestureStart);
      element.removeEventListener('gesturechange', onGestureChange);
      element.removeEventListener('gestureend', onGestureEnd);
    };
  }, [canvas, moveTo, view, zoomAt]);

  const reveal = useCallback(
    (point: Point) => {
      const current = field.target(CAMERA) ?? view();
      const at = toScreen(current, point);
      const { width, height } = viewport.current;
      const isInside =
        at.x >= INSETS.left &&
        at.x <= width - INSETS.right &&
        at.y >= INSETS.top &&
        at.y <= height - INSETS.bottom;
      if (isInside || width === 0) return;
      isFollowing.current = false;
      field.ease(
        CAMERA,
        cameraPose(current.x + width / 2 - at.x, current.y + height / 2 - at.y, current.scale),
      );
    },
    [field, view],
  );

  return {
    svgWorld,
    htmlWorld,
    view,
    fit: useCallback(() => fitNow(true), [fitNow]),
    zoomBy,
    moveTo,
    reveal,
    viewport: useCallback(() => viewport.current, []),
  };
}

/** The map's width over its height, in coarse steps so a resize relays it out only now and then. */
export function useViewAspect(canvas: RefObject<HTMLElement | null>): number {
  const [aspect, setAspect] = useState(DEFAULT_ASPECT);
  useLayoutEffect(() => {
    const element = canvas.current;
    if (!element) return;
    const measure = () => {
      const { width, height } = element.getBoundingClientRect();
      if (width < 1 || height < 1) return;
      setAspect(Math.round(clampAspect(width / height) * 5) / 5);
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [canvas]);
  return aspect;
}
