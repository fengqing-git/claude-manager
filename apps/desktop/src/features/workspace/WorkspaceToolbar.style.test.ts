// How the button that mends a failed start sits in the header, which no test page draws.
import { describe, expect, it } from 'vitest';
import tokens from '@/ui/tokens.css?raw';
import css from './WorkspaceToolbar.module.css?raw';

/** The declarations of the first rule written for exactly `selector`. */
function rule(selector: string): string {
  const start = css.indexOf(`\n${selector} {`);
  expect(start, selector).toBeGreaterThanOrEqual(0);
  return css.slice(start, css.indexOf('}', start));
}

/** The pixels a declaration of `property` lists, or a token is first given. */
function pixels(declarations: string, property: string): number[] {
  const value = new RegExp(`(?:^|[\\s;{])${property}:\\s*([^;]+);`).exec(declarations)?.[1];
  expect(value, property).toBeDefined();
  return (value ?? '').split(' ').map((one) => Number.parseFloat(one));
}

const [button = 0] = pixels(tokens, '--control-small');
const [line = 0] = pixels(tokens, '--leading-body');
/** Three pixels of ring, two away from the button. */
const RING = 5;

describe('the button beside why the account did not start', () => {
  it('takes no more height than the sentence, so that nothing moves for it', () => {
    const [margin = 0] = pixels(rule('.status .fix'), 'margin-block');
    expect(button + 2 * margin).toBeLessThanOrEqual(line);
  });

  it('is drawn whole with its focus ring, where the header cuts off what has no room', () => {
    const room = rule('.titles:has(.fix)');
    const [block = 0, inline = 0] = pixels(room, 'padding');
    expect(pixels(room, 'margin')).toEqual([-block, -inline]);
    expect(block).toBeGreaterThanOrEqual((button - line) / 2 + RING);
    expect(inline).toBeGreaterThanOrEqual(RING);
    const [header = 0] = pixels(tokens, '--page-header-height');
    const [name = 0] = pixels(tokens, '--leading-headline');
    expect(name + 2 * block).toBeLessThanOrEqual(header);
  });

  it('leaves the sentence the room where there is not enough for both, and keeps its icon', () => {
    const [padding] = pixels(rule('.titles[data-short] .fix'), 'padding');
    expect(padding).toBe(0);
    expect(rule('.titles[data-short] .fix')).toContain('width: var(--control-small);');
    expect(rule('.titles[data-short] .fix > span')).toContain('display: none;');
  });

  it('has the badge of the teams leave them its room', () => {
    expect(rule('.fix ~ .seats > span')).toContain('display: none;');
  });
});
