import type { Plugin } from 'vite';

/** The xterm.js packages, which carry VS Code's `KeyCodeUtils` namespace. */
export const XTERM_PACKAGES = [
  '@xterm/xterm',
  '@xterm/addon-fit',
  '@xterm/addon-search',
  '@xterm/addon-unicode11',
  '@xterm/addon-web-links',
  '@xterm/addon-webgl',
];

const ASSIGNMENT = /([\w$]+)\.toString=([\w$]+);/g;

/**
 * Rewrites `namespace.toString = fn;` into a property definition. The shell freezes
 * `Object.prototype` (Tauri's `freezePrototype`), and assigning a property that a frozen
 * prototype already has throws in strict code, so xterm's namespace setup would fail.
 */
export function defineToString(code: string): string {
  return code.replace(
    ASSIGNMENT,
    'Object.defineProperty($1,"toString",{value:$2,writable:true,enumerable:true,configurable:true});',
  );
}

/** Applies `defineToString` to xterm's modules, in the dev server and the build alike. */
export function xtermUnderFrozenPrototype(): Plugin {
  return {
    name: 'xterm-under-frozen-prototype',
    enforce: 'pre',
    transform(code, id) {
      if (!/[\\/]@xterm[\\/]/.test(id)) return null;
      const rewritten = defineToString(code);
      return rewritten === code ? null : { code: rewritten, map: null };
    },
  };
}
