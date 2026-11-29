import { createCanvasRenderer } from './canvasRenderer';
import type { Renderer, RendererKind } from './renderer';
import { createWebGlRenderer } from './webglRenderer';

/** The best renderer the canvas offers: WebGL 2, then WebGL 1, then 2D. */
export function createRenderer(canvas: HTMLCanvasElement, prefer?: RendererKind): Renderer | null {
  const order: RendererKind[] = ['webgl2', 'webgl', '2d'];
  for (const kind of prefer ? order.slice(order.indexOf(prefer)) : order) {
    const renderer =
      kind === '2d' ? createCanvasRenderer(canvas) : createWebGlRenderer(canvas, kind);
    if (renderer) return renderer;
  }
  return null;
}
