import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { describe, expect, it } from 'vitest';
import { defineToString, XTERM_PACKAGES } from './frozenPrototype';

const require = createRequire(import.meta.url);

describe('xterm under a frozen Object.prototype', () => {
  it('defines toString instead of assigning it', () => {
    expect(defineToString('(o=>{function s(l){}o.toString=s;o.x=1})(Q||(Q={}))')).toBe(
      '(o=>{function s(l){}Object.defineProperty(o,"toString",{value:s,writable:true,enumerable:true,configurable:true});o.x=1})(Q||(Q={}))',
    );
  });

  it('leaves no toString assignment in the xterm packages', () => {
    let rewritten = 0;
    for (const name of XTERM_PACKAGES) {
      const entry = require.resolve(name).replace(/\.js$/, '.mjs');
      const code = readFileSync(entry, 'utf8');
      const fixed = defineToString(code);
      if (fixed !== code) rewritten += 1;
      expect(fixed, name).not.toMatch(/[\w$]\.toString=/);
    }
    // xterm itself and the WebGL renderer carry the namespace.
    expect(rewritten).toBeGreaterThanOrEqual(2);
  });
});
