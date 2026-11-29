// Account pictures for the demo data, drawn here: no network, nobody's photo. The real background
// service hands out PNGs; these are SVGs, which an <img> shows the same way.
import type { InstanceAvatar } from '../types';

/** A short hash of the picture, as the background service names a version: 16 hex digits. */
export function pictureVersion(text: string): string {
  let first = 0x811c9dc5;
  let second = 0x9e3779b9;
  for (let index = 0; index < text.length; index += 1) {
    const code = text.charCodeAt(index);
    first = Math.imul(first ^ code, 0x01000193);
    second = Math.imul(second ^ code, 0x5bd1e995);
  }
  const hex = (value: number) => (value >>> 0).toString(16).padStart(8, '0');
  return `${hex(first)}${hex(second)}`;
}

function picture(svg: string): InstanceAvatar {
  const text = svg.replace(/\s*\n\s*/g, ' ').trim();
  return {
    version: pictureVersion(text),
    dataUrl: `data:image/svg+xml;charset=utf-8,${encodeURIComponent(text)}`,
  };
}

/** Dusk over hills: a low sun behind two ridges, a few stars. */
const DUSK = `
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512">
  <defs>
    <linearGradient id="sky" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#241750"/>
      <stop offset="0.42" stop-color="#6c3a9c"/>
      <stop offset="0.72" stop-color="#e2668f"/>
      <stop offset="1" stop-color="#ffb486"/>
    </linearGradient>
    <radialGradient id="glow" cx="0.5" cy="0.5" r="0.5">
      <stop offset="0" stop-color="#ffe6b8" stop-opacity="0.9"/>
      <stop offset="1" stop-color="#ffb486" stop-opacity="0"/>
    </radialGradient>
    <linearGradient id="far" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#5a2f7d"/>
      <stop offset="1" stop-color="#3a1f5f"/>
    </linearGradient>
    <linearGradient id="near" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#2a1747"/>
      <stop offset="1" stop-color="#170c2c"/>
    </linearGradient>
  </defs>
  <rect width="512" height="512" fill="url(#sky)"/>
  <g fill="#fff">
    <circle cx="88" cy="74" r="2.2" opacity="0.8"/>
    <circle cx="164" cy="128" r="1.6" opacity="0.6"/>
    <circle cx="392" cy="62" r="2" opacity="0.75"/>
    <circle cx="448" cy="150" r="1.4" opacity="0.5"/>
    <circle cx="300" cy="104" r="1.2" opacity="0.5"/>
  </g>
  <circle cx="256" cy="318" r="150" fill="url(#glow)"/>
  <circle cx="256" cy="318" r="70" fill="#fff0d2"/>
  <path d="M0 352 C70 318 112 300 168 322 C214 340 236 300 290 288 C346 276 392 318 440 312
    C470 308 494 300 512 296 V512 H0Z" fill="url(#far)"/>
  <path d="M0 404 C56 376 120 366 184 388 C240 408 288 372 344 364 C404 356 456 392 512 380
    V512 H0Z" fill="url(#near)"/>
</svg>`;

/** A lagoon from above: light water over deep green, with the contours of a sandbar. */
const LAGOON = `
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512">
  <defs>
    <radialGradient id="shallow" cx="0.3" cy="0.28" r="0.75">
      <stop offset="0" stop-color="#b8f0d8"/>
      <stop offset="0.35" stop-color="#45c2a4"/>
      <stop offset="0.75" stop-color="#11806f"/>
      <stop offset="1" stop-color="#0a4f4a"/>
    </radialGradient>
    <radialGradient id="sun" cx="0.78" cy="0.82" r="0.5">
      <stop offset="0" stop-color="#e6f9a6" stop-opacity="0.75"/>
      <stop offset="1" stop-color="#e6f9a6" stop-opacity="0"/>
    </radialGradient>
  </defs>
  <rect width="512" height="512" fill="url(#shallow)"/>
  <rect width="512" height="512" fill="url(#sun)"/>
  <g fill="none" stroke="#ffffff" stroke-linecap="round">
    <path d="M-20 300 C80 230 170 250 250 210 C330 170 380 90 540 70" stroke-width="6"
      opacity="0.55"/>
    <path d="M-20 340 C90 270 180 292 262 250 C344 208 400 132 540 116" stroke-width="3"
      opacity="0.35"/>
    <path d="M-20 384 C100 314 196 336 276 294 C356 252 420 182 540 166" stroke-width="2"
      opacity="0.24"/>
    <path d="M-20 430 C110 362 210 382 292 340 C372 298 440 232 540 220" stroke-width="1.5"
      opacity="0.16"/>
  </g>
  <path d="M-20 300 C80 230 170 250 250 210 C330 170 380 90 540 70 V-20 H-20Z"
    fill="#fdf3d6" opacity="0.14"/>
</svg>`;

export const SAMPLE_PICTURES = {
  personal: picture(DUSK),
  research: picture(LAGOON),
} as const;
