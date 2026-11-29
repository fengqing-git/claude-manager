import { act, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Collapse } from './Collapse';

describe('Collapse', () => {
  it('shows its content only while open', () => {
    const { rerender } = render(<Collapse isOpen={false}>shown</Collapse>);
    expect(screen.queryByText('shown')).not.toBeInTheDocument();
    rerender(<Collapse isOpen>shown</Collapse>);
    expect(screen.getByText('shown')).toBeInTheDocument();
    rerender(<Collapse isOpen={false}>shown</Collapse>);
    expect(screen.queryByText('shown')).not.toBeInTheDocument();
  });

  describe('with animations', () => {
    const animate = vi.fn();

    beforeEach(() => {
      vi.useFakeTimers();
      animate.mockReset();
      animate.mockImplementation(() => ({ cancel: vi.fn(), finish: vi.fn(), id: '' }));
      Object.defineProperty(Element.prototype, 'animate', { value: animate, configurable: true });
      Object.defineProperty(Element.prototype, 'getAnimations', {
        value: () => [],
        configurable: true,
      });
    });

    afterEach(() => {
      vi.useRealTimers();
      Reflect.deleteProperty(Element.prototype, 'animate');
      Reflect.deleteProperty(Element.prototype, 'getAnimations');
    });

    it('opens without motion when it starts open', () => {
      render(<Collapse isOpen>shown</Collapse>);
      expect(animate).not.toHaveBeenCalled();
    });

    it('folds away inert before it leaves the page', () => {
      const { rerender } = render(<Collapse isOpen={false}>shown</Collapse>);
      rerender(<Collapse isOpen>shown</Collapse>);
      expect(animate).toHaveBeenCalled();
      rerender(<Collapse isOpen={false}>shown</Collapse>);
      expect(screen.getByText('shown')).toHaveAttribute('inert');

      act(() => {
        vi.advanceTimersByTime(1000);
      });
      expect(screen.queryByText('shown')).not.toBeInTheDocument();
    });

    it('keeps showing what it showed last while it folds away', () => {
      const { rerender } = render(<Collapse isOpen={false}>{null}</Collapse>);
      rerender(<Collapse isOpen>the problem</Collapse>);
      rerender(<Collapse isOpen={false}>{null}</Collapse>);
      expect(screen.getByText('the problem')).toHaveAttribute('inert');
    });

    it('takes in the gap of its parent', () => {
      render(
        <Collapse isOpen gap="20px">
          shown
        </Collapse>,
      );
      const box = screen.getByText('shown');
      expect(box).toHaveAttribute('data-gap');
      expect(box.style.getPropertyValue('--collapse-gap')).toBe('20px');
    });
  });
});
