import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { QrCode } from './QrCode';

const TEXT = `CMPAIR1:CMC.MOE:${'A7'.repeat(180)}`;

describe('QrCode', () => {
  it('draws dark modules on white at whole pixels, keeping the text out of the page', () => {
    const { container } = render(<QrCode text={TEXT} label="QR" fallback="too long" />);
    const svg = screen.getByRole('img', { name: 'QR' });
    const [, , units] = (svg.getAttribute('viewBox') ?? '').split(' ').map(Number);
    // 376 characters take version 12: 65 modules and 8 of quiet zone, 3 pixels each.
    expect(units).toBe(73);
    expect(svg).toHaveAttribute('width', '219');
    expect(svg.querySelector('rect')).toHaveAttribute('fill', '#ffffff');
    expect(svg.querySelector('path')).toHaveAttribute('fill', '#000000');
    expect(container.innerHTML).not.toContain('CMPAIR1');
  });

  it('shows the fallback for a text no QR code holds', () => {
    render(<QrCode text={'x'.repeat(3000)} label="QR" fallback="too long" />);
    expect(screen.queryByRole('img')).toBeNull();
    expect(screen.getByText('too long')).toBeInTheDocument();
  });
});
