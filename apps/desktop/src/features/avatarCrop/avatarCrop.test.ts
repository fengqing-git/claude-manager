import { describe, expect, it } from 'vitest';
import {
  clampState,
  cropRect,
  initialState,
  MAX_ZOOM,
  moveBy,
  squareWithin,
  zoomTo,
} from './avatarCrop';

const frame = { viewport: 200, width: 800, height: 400 };

describe('the avatar crop', () => {
  it('starts centered, just covering the viewport', () => {
    const state = initialState(frame);
    // 400 high fills 200: half size, so 400 × 200 on screen, 100 hanging off each side.
    expect(state).toEqual({ zoom: 1, x: -100, y: 0 });
    expect(cropRect(frame, state)).toEqual({ sx: 200, sy: 0, size: 400 });
  });

  it('never uncovers the viewport, however far it is moved', () => {
    const state = initialState(frame);
    expect(moveBy(frame, state, 500, 500)).toEqual({ zoom: 1, x: 0, y: 0 });
    expect(moveBy(frame, state, -500, -500)).toEqual({ zoom: 1, x: -200, y: 0 });
  });

  it('zooms around the center and stays within its range', () => {
    const zoomed = zoomTo(frame, initialState(frame), 2);
    expect(zoomed).toEqual({ zoom: 2, x: -300, y: -100 });
    expect(cropRect(frame, zoomed)).toEqual({ sx: 300, sy: 100, size: 200 });
    expect(zoomTo(frame, zoomed, 10).zoom).toBe(MAX_ZOOM);
    expect(clampState(frame, { zoom: 0.2, x: 0, y: 0 }).zoom).toBe(1);
  });

  it('keeps the square inside the picture whatever rounding did to it', () => {
    expect(squareWithin(frame, { sx: -0.000001, sy: 0.4, size: 400.0000001 })).toEqual({
      sx: 0,
      sy: 0,
      size: 400,
    });
    expect(squareWithin(frame, { sx: 600.2, sy: 0, size: 200 })).toEqual({
      sx: 600,
      sy: 0,
      size: 200,
    });
    const inside = { sx: 123.5, sy: 50.25, size: 300 };
    expect(squareWithin(frame, inside)).toEqual(inside);
  });
});
