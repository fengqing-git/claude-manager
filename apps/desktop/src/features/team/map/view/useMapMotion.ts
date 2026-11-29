import { useCallback, useEffect, useState } from 'react';
import { usePageSeen } from '@/lib/pageVisibility';
import { useMediaQuery } from '@/lib/useMediaQuery';
import type { Pose } from '../layout/scene';
import { CAMERA } from '../motion/camera';
import { MotionField } from '../motion/MotionField';

/** The map's motion: it waits while the window is unseen and lands at once with reduced motion. */
export function useMotionField(): MotionField {
  const [field] = useState(() => new MotionField(undefined, CAMERA));
  const isSeen = usePageSeen();
  const isCalm = useMediaQuery('(prefers-reduced-motion: reduce)');
  useEffect(() => field.setUnseen(!isSeen), [field, isSeen]);
  useEffect(() => field.setCalm(isCalm), [field, isCalm]);
  useEffect(() => () => field.halt(), [field]);
  return field;
}

/** A ref that paints its element at `key`'s pose now and on every frame it moves. */
export function usePaint<E extends Element>(
  field: MotionField,
  key: string,
  paint: (element: E, pose: Pose) => void,
): (element: E | null) => (() => void) | undefined {
  return useCallback(
    (element: E | null) => (element ? field.paint(key, (pose) => paint(element, pose)) : undefined),
    [field, key, paint],
  );
}
