// Made-up pixels that look and compress roughly like Claude Desktop: flat panels, lines of
// anti-aliased text, a card. BGRA, premultiplied.

export interface Bgra {
  blue: number;
  green: number;
  red: number;
  alpha: number;
}

function random(seed: number): () => number {
  let state = seed >>> 0;
  return () => {
    state ^= state << 13;
    state ^= state >>> 17;
    state ^= state << 5;
    return (state >>> 0) / 4_294_967_296;
  };
}

/** The scale Linux renders this screen at: the page's own, to the nearest 120th, 1 to 4. */
export function screenScale(): number {
  return Math.min(4, Math.max(1, Math.round((window.devicePixelRatio || 1) * 120) / 120));
}

/** Buffer pixels for `logical` pixels at `scale`, rounded up as Linux sizes its buffers. */
export function bufferSide(logical: number, scale: number): number {
  return Math.ceil((logical * Math.round(scale * 120)) / 120);
}

export function fill(
  pixels: Uint8Array,
  width: number,
  rect: { x: number; y: number; width: number; height: number },
  color: Bgra,
): void {
  const word = new Uint32Array(1);
  new Uint8Array(word.buffer).set([color.blue, color.green, color.red, color.alpha]);
  const words = new Uint32Array(pixels.buffer, pixels.byteOffset, pixels.length / 4);
  for (let row = rect.y; row < rect.y + rect.height; row++) {
    words.fill(word[0] as number, row * width + rect.x, row * width + rect.x + rect.width);
  }
}

/**
 * A window of `width` × `height` logical pixels at `scale`, its top corners transparent
 * outside `cornerRadius`, as Claude Desktop's own frame draws them.
 */
export function paintWindow(
  width: number,
  height: number,
  scale: number,
  seed = 1,
  cornerRadius = 0,
): Uint8Array {
  const bufferWidth = bufferSide(width, scale);
  const bufferHeight = bufferSide(height, scale);
  const pixels = new Uint8Array(bufferWidth * bufferHeight * 4);
  const next = random(seed);
  const at = (value: number) => Math.round(value * scale);
  fill(
    pixels,
    bufferWidth,
    { x: 0, y: 0, width: bufferWidth, height: bufferHeight },
    {
      blue: 0xf0,
      green: 0xf5,
      red: 0xf9,
      alpha: 255,
    },
  );
  const sidebar = Math.min(width, 260);
  fill(
    pixels,
    bufferWidth,
    { x: 0, y: 0, width: at(sidebar), height: bufferHeight },
    {
      blue: 0xe6,
      green: 0xec,
      red: 0xf0,
      alpha: 255,
    },
  );
  const cardX = sidebar + 48;
  const cardWidth = Math.max(0, width - cardX - 48);
  if (cardWidth > 0 && height > 200) {
    fill(
      pixels,
      bufferWidth,
      { x: at(cardX), y: at(height - 150), width: at(cardWidth), height: at(110) },
      {
        blue: 0xff,
        green: 0xff,
        red: 0xff,
        alpha: 255,
      },
    );
  }
  // Lines of text: glyph-sized cells of a few shades, as anti-aliasing leaves them.
  for (let line = 56; line + 20 < height - 170; line += 28) {
    const left = line % 3 === 0 ? 24 : cardX;
    const right = left === 24 ? sidebar - 24 : width - 64 - Math.floor(next() * 200);
    for (let x = left; x < right; x += 8) {
      if (next() < 0.18) continue;
      paintGlyph(pixels, bufferWidth, at(x), at(line), at(7), at(14), next);
    }
  }
  roundTopCorners(pixels, bufferWidth, Math.round(cornerRadius * scale));
  return pixels;
}

/** Clears the top corners outside a circle of `radius`, as a rounded window frame leaves them. */
export function roundTopCorners(pixels: Uint8Array, width: number, radius: number): void {
  for (let y = 0; y < radius; y++) {
    for (let x = 0; x < radius; x++) {
      if (Math.hypot(radius - x - 0.5, radius - y - 0.5) <= radius) continue;
      pixels.fill(0, (y * width + x) * 4, (y * width + x) * 4 + 4);
      const mirrored = (y * width + width - 1 - x) * 4;
      pixels.fill(0, mirrored, mirrored + 4);
    }
  }
}

function paintGlyph(
  pixels: Uint8Array,
  bufferWidth: number,
  left: number,
  top: number,
  width: number,
  height: number,
  next: () => number,
): void {
  for (let y = top; y < top + height; y++) {
    for (let x = left; x < left + width; x++) {
      if (next() < 0.55) continue;
      const shade = 40 + Math.floor(next() * 4) * 50;
      const index = (y * bufferWidth + x) * 4;
      if (index + 3 >= pixels.length) return;
      pixels[index] = shade;
      pixels[index + 1] = shade;
      pixels[index + 2] = shade;
      pixels[index + 3] = 255;
    }
  }
}

/** A menu: rounded, opaque inside, with a soft translucent edge. */
export function paintPopup(width: number, height: number, scale: number): Uint8Array {
  const bufferWidth = bufferSide(width, scale);
  const bufferHeight = bufferSide(height, scale);
  const pixels = new Uint8Array(bufferWidth * bufferHeight * 4);
  const edge = 6 * scale;
  const radius = 10 * scale;
  for (let y = 0; y < bufferHeight; y++) {
    for (let x = 0; x < bufferWidth; x++) {
      const dx = Math.max(edge + radius - x, x - (bufferWidth - 1 - edge - radius), 0);
      const dy = Math.max(edge + radius - y, y - (bufferHeight - 1 - edge - radius), 0);
      const outside = Math.hypot(dx, dy) - radius;
      let alpha = 255;
      let value = 0xff;
      if (outside > 0) {
        alpha = Math.max(0, Math.round(70 * (1 - outside / edge)));
        value = 0;
      }
      const index = (y * bufferWidth + x) * 4;
      const premultiplied = Math.round((value * alpha) / 255);
      pixels[index] = premultiplied;
      pixels[index + 1] = premultiplied;
      pixels[index + 2] = premultiplied;
      pixels[index + 3] = alpha;
    }
  }
  for (let row = 0; row < 5; row++) {
    const top = Math.round(edge + (12 + row * 32) * scale);
    if (top + 14 * scale > bufferHeight - edge) break;
    const next = random(row + 7);
    for (let x = edge + 16 * scale; x < bufferWidth - edge - 40 * scale; x += 8 * scale) {
      if (next() < 0.2) continue;
      paintGlyph(
        pixels,
        bufferWidth,
        Math.round(x),
        top,
        Math.round(7 * scale),
        Math.round(14 * scale),
        next,
      );
    }
  }
  return pixels;
}
