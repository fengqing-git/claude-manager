import { clampSide, placeLayer, type Renderer } from './renderer';

/** The slow path for a webview without WebGL: one 2D canvas per surface. */
export function createCanvasRenderer(canvas: HTMLCanvasElement): Renderer | null {
  const screen = canvas.getContext('2d', { alpha: true });
  if (!screen) return null;
  const buffers = new Map<number, CanvasRenderingContext2D>();
  const maxSide = clampSide(8192);

  return {
    kind: '2d',
    maxSide,

    resize(id, width, height) {
      if (width < 1 || height < 1 || width > maxSide || height > maxSide) return false;
      const old = buffers.get(id);
      if (old && old.canvas.width === width && old.canvas.height === height) return true;
      const fresh = document.createElement('canvas').getContext('2d', { alpha: true });
      if (!fresh) return false;
      fresh.canvas.width = width;
      fresh.canvas.height = height;
      if (old) fresh.drawImage(old.canvas, 0, 0);
      buffers.set(id, fresh);
      return true;
    },

    upload(id, x, y, width, height, pixels) {
      const buffer = buffers.get(id);
      if (!buffer) return;
      const image = buffer.createImageData(width, height);
      const rgba = image.data;
      // ImageData is RGBA and not premultiplied.
      for (let index = 0; index < rgba.length; index += 4) {
        const alpha = pixels[index + 3] as number;
        if (alpha === 0) continue;
        const scale = 255 / alpha;
        rgba[index] = (pixels[index + 2] as number) * scale;
        rgba[index + 1] = (pixels[index + 1] as number) * scale;
        rgba[index + 2] = (pixels[index] as number) * scale;
        rgba[index + 3] = alpha;
      }
      buffer.putImageData(image, x, y);
    },

    remove(id) {
      buffers.delete(id);
    },

    draw(layers, ratio) {
      screen.setTransform(1, 0, 0, 1, 0, 0);
      screen.clearRect(0, 0, canvas.width, canvas.height);
      for (const layer of layers) {
        const buffer = buffers.get(layer.id);
        if (!buffer) continue;
        const { width, height } = buffer.canvas;
        if (layer.backdrop) {
          // ImageData is straight alpha: its colour is already the solid one.
          const [red, green, blue] = buffer.getImageData(Math.floor(width / 2), 0, 1, 1).data;
          screen.fillStyle = `rgb(${red ?? 0} ${green ?? 0} ${blue ?? 0})`;
          screen.fillRect(0, 0, canvas.width, canvas.height);
          continue;
        }
        const place = placeLayer(layer, buffer.canvas, ratio, canvas.width);
        screen.imageSmoothingEnabled = !place.isPixelExact;
        // A band stretches the first row.
        const rows = layer.band === undefined ? height : 1;
        screen.drawImage(
          buffer.canvas,
          0,
          0,
          width,
          rows,
          place.x,
          place.y,
          place.width,
          place.height,
        );
      }
    },
  };
}
