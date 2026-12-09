import { describe, expect, it } from 'vitest';
import { LIMITS } from './protocol';
import { Surfaces } from './surfaces';

function popup(id: number, x: number, y: number, width = 100, height = 50) {
  return { type: 'surface' as const, id, role: 'popup' as const, parent: 1, x, y, width, height };
}

describe('Surfaces', () => {
  it('sends everything outside popups to the toplevel, even before it has pixels', () => {
    const surfaces = new Surfaces(1);
    expect(surfaces.hit(5, 5)).toEqual({ id: 1, originX: 0, originY: 0 });
  });

  it('hits the topmost popup with pixels, in its own coordinates', () => {
    const surfaces = new Surfaces(1);
    surfaces.apply(popup(2, 10, 10));
    surfaces.apply(popup(3, 50, 30));
    // Without pixels a popup is not shown and takes no input.
    expect(surfaces.hit(60, 40).id).toBe(1);
    const second = surfaces.get(2);
    const third = surfaces.get(3);
    if (!second || !third) throw new Error('missing surfaces');
    second.buffer = { width: 200, height: 100, scale: 2 };
    third.buffer = { width: 100, height: 50, scale: 1 };
    expect(surfaces.hit(60, 40)).toEqual({ id: 3, originX: 50, originY: 30 });
    expect(surfaces.hit(20, 20)).toEqual({ id: 2, originX: 10, originY: 10 });
    expect(surfaces.hit(109.9, 59.9).id).toBe(3);
    expect(surfaces.hit(160, 81).id).toBe(1);
  });

  it('hits a popup at a fractional scale up to its logical edge, not its rounded-up buffer’s', () => {
    const surfaces = new Surfaces(1);
    surfaces.apply(popup(2, 37, 20, 1001, 701));
    const menu = surfaces.get(2);
    if (!menu) throw new Error('missing popup');
    // 1001 × 701 at 1.25 is 1251.25 × 876.25 buffer pixels, which Linux rounds up.
    menu.buffer = { width: 1252, height: 877, scale: 1.25 };
    expect(surfaces.hit(37 + 1000.9, 20 + 700.9).id).toBe(2);
    expect(surfaces.hit(37 + 1001, 30).id).toBe(1);
    expect(surfaces.hit(40, 20 + 701.2).id).toBe(1);
    // 6 logical pixels at 140 / 120 are exactly 7 buffer pixels.
    menu.buffer = { width: 7, height: 7, scale: 140 / 120 };
    expect(surfaces.hit(37 + 5.9, 20 + 5.9).id).toBe(2);
    expect(surfaces.hit(37 + 6, 20).id).toBe(1);
  });

  it('stacks toplevels under popups, popups in the order they appeared', () => {
    const surfaces = new Surfaces(1);
    surfaces.apply(popup(5, 0, 0));
    surfaces.apply(popup(4, 0, 0));
    surfaces.apply({ ...popup(5, 9, 9), width: 10 });
    for (const id of [1, 4, 5]) {
      const surface = surfaces.ensure(id);
      if (surface) surface.buffer = { width: 1, height: 1, scale: 1 };
    }
    expect(surfaces.visible().map((surface) => surface.id)).toEqual([1, 5, 4]);
  });

  it('keeps a toplevel at its window corner whatever position it is sent', () => {
    const surfaces = new Surfaces(1);
    const toplevel = surfaces.apply({ ...popup(1, 30, 40), role: 'toplevel' });
    if (!toplevel) throw new Error('missing toplevel');
    expect(surfaces.origin(toplevel)).toEqual({ x: 0, y: 0 });
  });

  it('holds at most the number of surfaces a session may have', () => {
    const surfaces = new Surfaces(1);
    for (let id = 2; id <= LIMITS.surfaces; id++) expect(surfaces.ensure(id)).not.toBeNull();
    expect(surfaces.ensure(LIMITS.surfaces + 1)).toBeNull();
    surfaces.remove(2);
    expect(surfaces.ensure(LIMITS.surfaces + 1)).not.toBeNull();
  });
});
