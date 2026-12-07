import { describe, expect, it, type Mock, vi } from 'vitest';
import { createCanvasRenderer } from './canvasRenderer';
import type { Layer } from './renderer';

interface Recording {
  canvas: HTMLCanvasElement;
  imageSmoothingEnabled: boolean;
  drawImage: Mock;
}

/** Draws a 1252 × 877 buffer on a canvas 2560 pixels wide, through 2D contexts that record. */
function drawn(layer: Layer, ratio: number) {
  const contexts = new Map<HTMLCanvasElement, Recording>();
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockImplementation(function (
    this: HTMLCanvasElement,
  ) {
    const context = contexts.get(this) ?? {
      canvas: this,
      imageSmoothingEnabled: true,
      setTransform: () => {},
      clearRect: () => {},
      drawImage: vi.fn(),
    };
    contexts.set(this, context);
    return context as never;
  });
  const canvas = document.createElement('canvas');
  canvas.width = 2560;
  canvas.height = 1600;
  const renderer = createCanvasRenderer(canvas);
  if (!renderer) throw new Error('no renderer');
  renderer.resize(layer.id, 1252, 877);
  renderer.draw([layer], ratio);
  const screen = contexts.get(canvas);
  return { smooth: screen?.imageSmoothingEnabled, target: screen?.drawImage.mock.lastCall };
}

describe('createCanvasRenderer', () => {
  it('copies a buffer drawn at the canvas’s own 1.25 pixel for pixel', () => {
    const { smooth, target } = drawn({ id: 2, x: 37, y: 9, scale: 1.25 }, 1.25);
    expect(smooth).toBe(false);
    expect(target?.slice(1)).toEqual([0, 0, 1252, 877, 46, 11, 1252, 877]);
  });

  it('leaves out the part of a pixel past the surface’s edge', () => {
    const { target } = drawn({ id: 2, x: 0, y: 0, scale: 1.25 }, 1.25);
    expect(target?.slice(1)).toEqual([0, 0, 1251, 876, 0, 0, 1251, 876]);
  });

  it('scales a buffer of another scale smoothly', () => {
    const { smooth, target } = drawn({ id: 2, x: 37, y: 9, scale: 2 }, 1.25);
    expect(smooth).toBe(true);
    expect(target?.slice(1)).toEqual([0, 0, 1252, 877, 46.25, 11.25, 782.5, 548.125]);
  });
});
