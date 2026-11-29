import { type KeyboardEvent, type PointerEvent, useEffect, useRef } from 'react';
import { type CropFrame, type CropState, MIN_ZOOM, moveBy, zoomTo } from './avatarCrop';

const STEP = 8;
const LARGE_STEP = 32;
export const ZOOM_STEP = 0.1;

/** WebKit's pinch on a trackpad, which no standard event reports. */
type GestureEvent = Event & { scale: number };

export interface CropGestures {
  frame: CropFrame | null;
  crop: CropState;
  setCrop: (crop: CropState) => void;
  /** Return in the picture: what 「儲存」 does. */
  onSubmit: () => void;
}

/**
 * Moving and zooming the picture under the mask: drag, arrow keys (Shift for larger steps),
 * + and −, the wheel, and a trackpad pinch, which zoom around the pointer.
 */
export function useCropGestures(viewport: HTMLElement | null, gestures: CropGestures) {
  const { frame, crop, setCrop, onSubmit } = gestures;
  const drag = useRef<{ x: number; y: number; start: CropState } | null>(null);
  const latest = useRef(gestures);
  latest.current = gestures;

  // Listened to directly: React's wheel listener is passive, and the sheet must not scroll.
  useEffect(() => {
    const element = viewport;
    if (!element) return;
    let pinchStart = MIN_ZOOM;
    const onWheel = (event: WheelEvent) => {
      const { frame: current, crop: state, setCrop: set } = latest.current;
      if (!current) return;
      event.preventDefault();
      const box = element.getBoundingClientRect();
      const factor = Math.exp(-event.deltaY * (event.ctrlKey ? 0.01 : 0.002));
      set(
        zoomTo(current, state, state.zoom * factor, {
          x: event.clientX - box.left,
          y: event.clientY - box.top,
        }),
      );
    };
    const onGestureStart = (event: Event) => {
      event.preventDefault();
      pinchStart = latest.current.crop.zoom;
    };
    const onGestureChange = (event: Event) => {
      const { frame: current, crop: state, setCrop: set } = latest.current;
      if (!current) return;
      event.preventDefault();
      set(zoomTo(current, state, pinchStart * (event as GestureEvent).scale));
    };
    element.addEventListener('wheel', onWheel, { passive: false });
    element.addEventListener('gesturestart', onGestureStart);
    element.addEventListener('gesturechange', onGestureChange);
    return () => {
      element.removeEventListener('wheel', onWheel);
      element.removeEventListener('gesturestart', onGestureStart);
      element.removeEventListener('gesturechange', onGestureChange);
    };
  }, [viewport]);

  const onPointerDown = (event: PointerEvent<HTMLElement>) => {
    if (!frame || event.button !== 0) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    drag.current = { x: event.clientX, y: event.clientY, start: crop };
  };
  const onPointerMove = (event: PointerEvent<HTMLElement>) => {
    const start = drag.current;
    if (!start || !frame) return;
    setCrop(moveBy(frame, start.start, event.clientX - start.x, event.clientY - start.y));
  };
  const endDrag = (event: PointerEvent<HTMLElement>) => {
    if (event.currentTarget.hasPointerCapture(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId);
    }
    drag.current = null;
  };

  const onKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    if (!frame) return;
    const step = event.shiftKey ? LARGE_STEP : STEP;
    const moves: Record<string, [number, number]> = {
      ArrowLeft: [step, 0],
      ArrowRight: [-step, 0],
      ArrowUp: [0, step],
      ArrowDown: [0, -step],
    };
    const move = moves[event.key];
    if (move) {
      setCrop(moveBy(frame, crop, move[0], move[1]));
    } else if (event.key === '+' || event.key === '=') {
      setCrop(zoomTo(frame, crop, crop.zoom + ZOOM_STEP));
    } else if (event.key === '-' || event.key === '_') {
      setCrop(zoomTo(frame, crop, crop.zoom - ZOOM_STEP));
    } else if (event.key === 'Enter') {
      onSubmit();
    } else {
      return;
    }
    event.preventDefault();
  };

  return {
    onPointerDown,
    onPointerMove,
    onPointerUp: endDrag,
    onPointerCancel: endDrag,
    onKeyDown,
  };
}
