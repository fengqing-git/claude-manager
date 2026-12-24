import { render } from '@testing-library/react';
import { useRef } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useFieldLayout } from './useFieldLayout';

// jsdom lays nothing out: a field is measured here as 8 px a character on 21 px lines, 300 px
// wide beside ＋ and Send and 380 px across the whole row.
const CHAR_PX = 8;
const LINE_PX = 21;
const PADDING_PX = 7;
const ROW_PX = 396;
const INLINE_PX = 300;
const WIDE_PX = 380;

function Field({ text }: { text: string }) {
  const field = useRef<HTMLTextAreaElement>(null);
  const isTall = useFieldLayout(field, text);
  return (
    <div data-testid="row" data-tall={isTall || undefined}>
      <textarea ref={field} value={text} readOnly />
    </div>
  );
}

const row = () => document.querySelector('[data-testid="row"]') as HTMLElement;
const field = () => document.querySelector('textarea') as HTMLTextAreaElement;

beforeEach(() => {
  const realStyle = window.getComputedStyle;
  vi.spyOn(window, 'getComputedStyle').mockImplementation((element) => {
    const style = realStyle(element);
    if (!(element instanceof HTMLTextAreaElement)) return style;
    return { ...style, minHeight: `${LINE_PX + PADDING_PX}px` } as CSSStyleDeclaration;
  });
  vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockImplementation(function (
    this: HTMLElement,
  ) {
    if (!(this instanceof HTMLTextAreaElement)) return ROW_PX;
    return this.parentElement?.hasAttribute('data-tall') ? WIDE_PX : INLINE_PX;
  });
  vi.spyOn(HTMLElement.prototype, 'scrollHeight', 'get').mockImplementation(function (
    this: HTMLElement,
  ) {
    if (!(this instanceof HTMLTextAreaElement)) return 0;
    const width = Number.parseFloat(this.style.maxWidth) || this.clientWidth;
    const lines = Math.max(1, Math.ceil((this.value.length * CHAR_PX) / width));
    return lines * LINE_PX + PADDING_PX;
  });
});

afterEach(() => vi.restoreAllMocks());

describe('the message box field', () => {
  it('stays between ＋ and Send while the text fits one line there', () => {
    render(<Field text={'x'.repeat(30)} />);
    expect(row()).not.toHaveAttribute('data-tall');
    expect(field().style.height).toBe(`${LINE_PX + PADDING_PX}px`);
  });

  it('takes the whole width once the text outgrows that line, and grows with it', () => {
    const { rerender } = render(<Field text={'x'.repeat(30)} />);
    rerender(<Field text={'x'.repeat(40)} />);
    expect(row()).toHaveAttribute('data-tall');
    // 320 px of text on a 380 px line: one line again, across the whole width.
    expect(field().style.height).toBe(`${LINE_PX + PADDING_PX}px`);
    rerender(<Field text={'x'.repeat(100)} />);
    expect(row()).toHaveAttribute('data-tall');
    expect(field().style.height).toBe(`${3 * LINE_PX + PADDING_PX}px`);
  });

  it('goes back beside ＋ and Send only once the text fits there again', () => {
    const { rerender } = render(<Field text={'x'.repeat(40)} />);
    expect(row()).toHaveAttribute('data-tall');
    // Fits the whole width but not the line beside the buttons: no flicker between the two.
    rerender(<Field text={'x'.repeat(39)} />);
    expect(row()).toHaveAttribute('data-tall');
    rerender(<Field text={'x'.repeat(36)} />);
    expect(row()).not.toHaveAttribute('data-tall');
  });

  it('is never lower while it is measured, so the conversation above keeps its place', () => {
    const boxed = 256;
    vi.spyOn(HTMLElement.prototype, 'offsetHeight', 'get').mockReturnValue(boxed);
    const { rerender } = render(<Field text={'x'.repeat(100)} />);
    const held: string[] = [];
    vi.spyOn(field(), 'scrollHeight', 'get').mockImplementation(() => {
      held.push(row().style.minHeight);
      return LINE_PX + PADDING_PX;
    });
    rerender(<Field text={'x'.repeat(101)} />);
    expect(held.length).toBeGreaterThan(0);
    expect(new Set(held)).toEqual(new Set([`${boxed}px`]));
    expect(row().style.minHeight).toBe('');
  });

  it('is one line again as soon as it is emptied', () => {
    const { rerender } = render(<Field text={'x'.repeat(100)} />);
    expect(row()).toHaveAttribute('data-tall');
    rerender(<Field text="" />);
    expect(row()).not.toHaveAttribute('data-tall');
    expect(field().style.height).toBe(`${LINE_PX + PADDING_PX}px`);
  });
});
