import { type PointerEvent, useRef, useState } from 'react';
import type { Pose } from '../layout/scene';
import { cameraPose } from '../motion/camera';
import type { MapCamera } from './useMapCamera';

/** A press that moves less than this is a click; more, and it pans. */
const DRAG_SLOP = 4;
/** A second press on the same node this soon is the rest of a double click, not a new one. */
const REPEAT_MS = 400;

/** The node a pointer is over: whatever carries `data-node`, drawn or written. */
export const nodeOf = (target: EventTarget | null): string | null =>
  target instanceof Element
    ? (target.closest('[data-node]')?.getAttribute('data-node') ?? null)
    : null;

interface Press {
  x: number;
  y: number;
  view: Pose;
  node: string | null;
  moved: boolean;
}

/**
 * The hand on the map: hovering finds a node, a press on one activates it, and a press that
 * moves pans the view instead, whatever it started on. A cancelled press does nothing, and a
 * double click counts once.
 */
export function useMapPointer(camera: MapCamera, activate: (node: string | null) => void) {
  const [hovered, setHovered] = useState<string | null>(null);
  const [isPanning, setPanning] = useState(false);
  const press = useRef<Press | null>(null);
  const lastActivation = useRef<{ node: string | null; at: number } | null>(null);

  const release = (event: PointerEvent<HTMLElement>) => {
    press.current = null;
    if (event.currentTarget.hasPointerCapture?.(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId);
    }
    setPanning(false);
  };

  const onPointerDown = (event: PointerEvent<HTMLElement>) => {
    if (event.button !== 0) return;
    // Controls over the map keep their own presses.
    if ((event.target as Element).closest('button, [role="radio"], [role="toolbar"]')) return;
    press.current = {
      x: event.clientX,
      y: event.clientY,
      view: camera.view(),
      node: nodeOf(event.target),
      moved: false,
    };
    event.currentTarget.setPointerCapture?.(event.pointerId);
  };

  const onPointerMove = (event: PointerEvent<HTMLElement>) => {
    const held = press.current;
    // No button down any more: the release was lost (outside the window, say); this is a hover.
    if (held && event.buttons === 0) release(event);
    if (!press.current) {
      const node = nodeOf(event.target);
      if (node !== hovered) setHovered(node);
      return;
    }
    const current = press.current;
    const dx = event.clientX - current.x;
    const dy = event.clientY - current.y;
    if (!current.moved && Math.hypot(dx, dy) < DRAG_SLOP) return;
    if (!current.moved) {
      current.moved = true;
      setPanning(true);
      setHovered(null);
    }
    camera.moveTo(cameraPose(current.view.x + dx, current.view.y + dy, current.view.scale));
  };

  const onPointerUp = (event: PointerEvent<HTMLElement>) => {
    const held = press.current;
    release(event);
    if (!held || held.moved) return;
    const now = event.timeStamp;
    const last = lastActivation.current;
    if (last && last.node === held.node && now - last.at < REPEAT_MS) return;
    lastActivation.current = { node: held.node, at: now };
    activate(held.node);
  };

  const onPointerLeave = () => {
    if (press.current === null) setHovered(null);
  };

  return {
    hovered,
    clearHover: () => setHovered(null),
    isPanning,
    handlers: {
      onPointerDown,
      onPointerMove,
      onPointerUp,
      onPointerCancel: release,
      onPointerLeave,
    },
  };
}
