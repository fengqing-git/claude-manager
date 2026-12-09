import { describe, expect, it, vi } from 'vitest';
import type { Layer } from './renderer';
import { createWebGlRenderer } from './webglRenderer';

/**
 * Draws a 1252 × 877 buffer on a canvas 2560 pixels wide through a WebGL context that answers
 * every call and records it; its constants are their own names, its uniforms theirs.
 */
function drawn(layer: Layer, ratio: number) {
  const canvas = document.createElement('canvas');
  canvas.width = 2560;
  canvas.height = 1600;
  const calls: unknown[][] = [];
  const gl = new Proxy(
    {},
    {
      get: (_, name) => {
        if (typeof name !== 'string') return undefined;
        if (name === 'drawingBufferWidth') return canvas.width;
        if (name === 'drawingBufferHeight') return canvas.height;
        if (/^[A-Z0-9_]+$/.test(name)) return name;
        return (...args: unknown[]) => {
          calls.push([name, ...args]);
          if (name === 'getParameter') return 16_384;
          if (name === 'isContextLost') return false;
          if (name === 'getUniformLocation') return args[1];
          return {};
        };
      },
    },
  );
  vi.spyOn(canvas, 'getContext').mockReturnValue(gl as never);
  const renderer = createWebGlRenderer(canvas, 'webgl2');
  if (!renderer) throw new Error('no renderer');
  renderer.resize(layer.id, 1252, 877);
  calls.length = 0;
  renderer.draw([layer], ratio);
  return {
    rect: calls.find(([name, uniform]) => name === 'uniform4f' && uniform === 'rect')?.slice(2),
    source: calls.find(([name, uniform]) => name === 'uniform4f' && uniform === 'source')?.slice(2),
    filters: calls.filter(([name]) => name === 'texParameteri').map((call) => call[3]),
  };
}

describe('createWebGlRenderer', () => {
  it('draws a buffer at the canvas’s own 1.25 pixel for pixel, unfiltered', () => {
    expect(drawn({ id: 2, x: 37, y: 9, scale: 1.25 }, 1.25)).toEqual({
      rect: [46, 11, 1252, 877],
      source: [0, 0, 1, 1],
      filters: ['NEAREST', 'NEAREST'],
    });
  });

  it('leaves out the part of a pixel past the surface’s edge', () => {
    expect(drawn({ id: 2, x: 0, y: 0, scale: 1.25 }, 1.25)).toEqual({
      rect: [0, 0, 1251, 876],
      source: [0, 0, 1251 / 1252, 876 / 877],
      filters: ['NEAREST', 'NEAREST'],
    });
  });

  it('scales a buffer of another scale with linear filtering', () => {
    expect(drawn({ id: 2, x: 37, y: 9, scale: 2 }, 1.25)).toEqual({
      rect: [46.25, 11.25, 782.5, 548.125],
      source: [0, 0, 1, 1],
      filters: [],
    });
  });
});
