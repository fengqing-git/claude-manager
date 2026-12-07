import { clampSide, placeLayer, type Renderer } from './renderer';

// Pixels are uploaded as they come, BGRA bytes into an RGBA texture; the shader swaps red and
// blue back. They are premultiplied, so popups blend with ONE, ONE_MINUS_SRC_ALPHA. `opaque`
// turns one premultiplied texel into a solid colour, for the backdrop.

const VERTEX_300 = `#version 300 es
in vec2 corner;
uniform vec4 rect;
uniform vec4 source;
uniform vec2 viewport;
out highp vec2 uv;
void main() {
  uv = source.xy + corner * source.zw;
  vec2 position = (rect.xy + corner * rect.zw) / viewport * 2.0 - 1.0;
  gl_Position = vec4(position.x, -position.y, 0.0, 1.0);
}`;

const FRAGMENT_300 = `#version 300 es
precision highp float;
uniform sampler2D pixels;
uniform float opaque;
in highp vec2 uv;
out vec4 color;
void main() {
  vec4 texel = texture(pixels, uv).bgra;
  color = opaque > 0.5 ? vec4(texel.a > 0.0 ? texel.rgb / texel.a : texel.rgb, 1.0) : texel;
}`;

const VERTEX_100 = `attribute vec2 corner;
uniform vec4 rect;
uniform vec4 source;
uniform vec2 viewport;
varying highp vec2 uv;
void main() {
  uv = source.xy + corner * source.zw;
  vec2 position = (rect.xy + corner * rect.zw) / viewport * 2.0 - 1.0;
  gl_Position = vec4(position.x, -position.y, 0.0, 1.0);
}`;

const FRAGMENT_100 = `precision highp float;
uniform sampler2D pixels;
uniform float opaque;
varying highp vec2 uv;
void main() {
  vec4 texel = texture2D(pixels, uv).bgra;
  gl_FragColor = opaque > 0.5 ? vec4(texel.a > 0.0 ? texel.rgb / texel.a : texel.rgb, 1.0) : texel;
}`;

type Context = WebGL2RenderingContext | WebGLRenderingContext;

interface Texture {
  texture: WebGLTexture;
  width: number;
  height: number;
  filter: number;
}

interface Program {
  program: WebGLProgram;
  quad: WebGLBuffer;
  corner: number;
  rect: WebGLUniformLocation;
  source: WebGLUniformLocation;
  opaque: WebGLUniformLocation;
  viewport: WebGLUniformLocation;
}

const ATTRIBUTES: WebGLContextAttributes = {
  alpha: true,
  premultipliedAlpha: true,
  antialias: false,
  depth: false,
  stencil: false,
  preserveDrawingBuffer: false,
};

export function createWebGlRenderer(
  canvas: HTMLCanvasElement,
  kind: 'webgl2' | 'webgl',
): Renderer | null {
  const gl = canvas.getContext(kind, ATTRIBUTES) as Context | null;
  if (!gl) return null;
  const isWebGl2 = kind === 'webgl2';
  let program = buildProgram(gl, isWebGl2);
  if (!program) return null;
  const textures = new Map<number, Texture>();
  const maxSide = clampSide(gl.getParameter(gl.MAX_TEXTURE_SIZE) as number);

  const allocate = (width: number, height: number): Texture | null => {
    const texture = gl.createTexture();
    if (!texture) return null;
    gl.bindTexture(gl.TEXTURE_2D, texture);
    if (isWebGl2) {
      (gl as WebGL2RenderingContext).texStorage2D(
        gl.TEXTURE_2D,
        1,
        (gl as WebGL2RenderingContext).RGBA8,
        width,
        height,
      );
    } else {
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, width, height, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
    }
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    return { texture, width, height, filter: gl.LINEAR };
  };

  // Lost with the GPU (a driver reset, too many contexts); the pixels are gone with it, so the
  // buffers come back empty and fill in as Linux draws again.
  canvas.addEventListener('webglcontextlost', (event) => event.preventDefault());
  canvas.addEventListener('webglcontextrestored', () => {
    program = buildProgram(gl, isWebGl2);
    for (const [id, old] of textures) {
      const fresh = allocate(old.width, old.height);
      if (fresh) textures.set(id, fresh);
      else textures.delete(id);
    }
  });

  return {
    kind,
    maxSide,

    resize(id, width, height) {
      if (width < 1 || height < 1 || width > maxSide || height > maxSide) return false;
      const old = textures.get(id);
      if (old && old.width === width && old.height === height) return true;
      const fresh = allocate(width, height);
      if (!fresh) return false;
      if (old) {
        copyOverlap(gl, old, fresh);
        gl.deleteTexture(old.texture);
      }
      textures.set(id, fresh);
      return true;
    },

    upload(id, x, y, width, height, pixels) {
      const texture = textures.get(id);
      if (!texture) return;
      gl.bindTexture(gl.TEXTURE_2D, texture.texture);
      gl.texSubImage2D(gl.TEXTURE_2D, 0, x, y, width, height, gl.RGBA, gl.UNSIGNED_BYTE, pixels);
    },

    remove(id) {
      const texture = textures.get(id);
      if (texture) gl.deleteTexture(texture.texture);
      textures.delete(id);
    },

    draw(layers, ratio) {
      gl.viewport(0, 0, gl.drawingBufferWidth, gl.drawingBufferHeight);
      gl.clearColor(0, 0, 0, 0);
      gl.clear(gl.COLOR_BUFFER_BIT);
      if (!program || gl.isContextLost()) return;
      // biome-ignore lint/correctness/useHookAtTopLevel: WebGL, not a React hook.
      gl.useProgram(program.program);
      gl.bindBuffer(gl.ARRAY_BUFFER, program.quad);
      gl.enableVertexAttribArray(program.corner);
      gl.vertexAttribPointer(program.corner, 2, gl.FLOAT, false, 0, 0);
      gl.uniform2f(program.viewport, gl.drawingBufferWidth, gl.drawingBufferHeight);
      gl.enable(gl.BLEND);
      gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
      gl.activeTexture(gl.TEXTURE0);
      for (const layer of layers) {
        const texture = textures.get(layer.id);
        if (!texture) continue;
        gl.bindTexture(gl.TEXTURE_2D, texture.texture);
        const place = placeLayer(layer, texture, ratio, canvas.width);
        const filter = place.isPixelExact ? gl.NEAREST : gl.LINEAR;
        if (texture.filter !== filter) {
          gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, filter);
          gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, filter);
          texture.filter = filter;
        }
        const firstRow = 0.5 / texture.height;
        if (layer.backdrop) {
          // One texel, the middle of the first row, over the whole canvas.
          const middle = (Math.floor(texture.width / 2) + 0.5) / texture.width;
          gl.uniform4f(program.rect, 0, 0, gl.drawingBufferWidth, gl.drawingBufferHeight);
          gl.uniform4f(program.source, middle, firstRow, 0, 0);
          gl.uniform1f(program.opaque, 1);
        } else {
          gl.uniform4f(program.rect, place.x, place.y, place.width, place.height);
          const across = place.source.width / texture.width;
          // A band samples the middle of the first row all the way down.
          if (layer.band === undefined) {
            gl.uniform4f(program.source, 0, 0, across, place.source.height / texture.height);
          } else {
            gl.uniform4f(program.source, 0, firstRow, across, 0);
          }
          gl.uniform1f(program.opaque, 0);
        }
        gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
      }
    },
  };
}

function copyOverlap(gl: Context, from: Texture, to: Texture): void {
  const framebuffer = gl.createFramebuffer();
  if (!framebuffer) return;
  gl.bindFramebuffer(gl.FRAMEBUFFER, framebuffer);
  gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, from.texture, 0);
  if (gl.checkFramebufferStatus(gl.FRAMEBUFFER) === gl.FRAMEBUFFER_COMPLETE) {
    gl.bindTexture(gl.TEXTURE_2D, to.texture);
    const width = Math.min(from.width, to.width);
    const height = Math.min(from.height, to.height);
    gl.copyTexSubImage2D(gl.TEXTURE_2D, 0, 0, 0, 0, 0, width, height);
  }
  gl.bindFramebuffer(gl.FRAMEBUFFER, null);
  gl.deleteFramebuffer(framebuffer);
}

function buildProgram(gl: Context, isWebGl2: boolean): Program | null {
  const vertex = compile(gl, gl.VERTEX_SHADER, isWebGl2 ? VERTEX_300 : VERTEX_100);
  const fragment = compile(gl, gl.FRAGMENT_SHADER, isWebGl2 ? FRAGMENT_300 : FRAGMENT_100);
  const program = gl.createProgram();
  if (!vertex || !fragment || !program) return null;
  gl.attachShader(program, vertex);
  gl.attachShader(program, fragment);
  gl.linkProgram(program);
  gl.deleteShader(vertex);
  gl.deleteShader(fragment);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
    console.warn('desktop window: shader program did not link', gl.getProgramInfoLog(program));
    return null;
  }
  const quad = gl.createBuffer();
  const rect = gl.getUniformLocation(program, 'rect');
  const source = gl.getUniformLocation(program, 'source');
  const opaque = gl.getUniformLocation(program, 'opaque');
  const viewport = gl.getUniformLocation(program, 'viewport');
  if (!quad || !rect || !source || !opaque || !viewport) return null;
  gl.bindBuffer(gl.ARRAY_BUFFER, quad);
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([0, 0, 1, 0, 0, 1, 1, 1]), gl.STATIC_DRAW);
  // biome-ignore lint/correctness/useHookAtTopLevel: WebGL, not a React hook.
  gl.useProgram(program);
  gl.uniform1i(gl.getUniformLocation(program, 'pixels'), 0);
  const corner = gl.getAttribLocation(program, 'corner');
  return { program, quad, corner, rect, source, opaque, viewport };
}

function compile(gl: Context, type: number, source: string): WebGLShader | null {
  const shader = gl.createShader(type);
  if (!shader) return null;
  gl.shaderSource(shader, source);
  gl.compileShader(shader);
  if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
    console.warn('desktop window: shader did not compile', gl.getShaderInfoLog(shader));
    gl.deleteShader(shader);
    return null;
  }
  return shader;
}
