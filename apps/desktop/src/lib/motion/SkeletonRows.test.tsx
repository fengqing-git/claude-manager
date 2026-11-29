import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { SkeletonRows } from './SkeletonRows';

describe('SkeletonRows', () => {
  it('tells screen readers what is loading and hides its placeholder rows', () => {
    const { container } = render(<SkeletonRows label="Loading proxies" rows={4} lead="dot" />);
    const status = screen.getByRole('status', { name: 'Loading proxies' });
    // Said in words inside the live region, not only as its label.
    expect(status).toHaveTextContent('Loading proxies');
    expect(container.querySelectorAll('[aria-hidden="true"]')).toHaveLength(4);
  });

  it('draws a settings group with one line per row', () => {
    render(<SkeletonRows label="Loading" variant="settings" rows={2} />);
    const status = screen.getByRole('status');
    expect(status).toHaveAttribute('data-variant', 'settings');
    expect(status.querySelectorAll('[style]')).toHaveLength(2);
  });
});
