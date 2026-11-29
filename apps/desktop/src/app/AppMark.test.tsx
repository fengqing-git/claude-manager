import { render } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { AppMark } from './AppMark';

describe('AppMark', () => {
  it('stays out of the accessibility tree', () => {
    const { container } = render(<AppMark />);
    expect(container.querySelector('svg')).toHaveAttribute('aria-hidden', 'true');
  });

  it('fills each mark with its own gradients when several are on screen', () => {
    const { container } = render(
      <>
        <AppMark />
        <AppMark />
      </>,
    );
    const ids = Array.from(container.querySelectorAll('linearGradient'), (gradient) => gradient.id);
    expect(new Set(ids).size).toBe(4);
    const fills = Array.from(container.querySelectorAll('path'), (path) =>
      path.getAttribute('fill'),
    );
    expect(fills).toEqual(ids.map((id) => `url(#${id})`));
  });
});
