import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { terminalTheme } from '@/features/terminal/theme';
import { parseHex } from '@/features/wallpaper/surfaces';
import { contrast, type Rgb } from '@/features/wallpaper/tones';
import { TerminalPreview } from './TerminalPreview';

function rgbOf(value: string): Rgb {
  const parts = /rgba?\((\d+), (\d+), (\d+)/.exec(value);
  return parts ? [Number(parts[1]), Number(parts[2]), Number(parts[3])] : [0, 0, 0];
}

describe('TerminalPreview', () => {
  it('paints the theme as it is without a wallpaper', () => {
    const theme = terminalTheme('dark', 'dark');
    render(<TerminalPreview theme={theme} fontSize={12} label="預覽" />);
    const figure = screen.getByRole('figure', { name: '預覽' });
    expect(figure.style.background).toBe('rgb(30, 30, 32)');
    expect(screen.getByText('? for shortcuts').style.color).toBe('rgb(142, 142, 147)');
  });

  it('is see-through over a wallpaper, its colors stepped up against the worst backdrop', () => {
    const theme = terminalTheme('dark', 'dark');
    const backdrop = '#6e6a70';
    render(
      <TerminalPreview
        theme={theme}
        fontSize={12}
        label="預覽"
        background="rgb(30 30 32 / 40%)"
        backdrop={`${backdrop}00`}
      />,
    );
    const figure = screen.getByRole('figure', { name: '預覽' });
    expect(figure.style.background).toBe('rgba(30, 30, 32, 0.4)');
    const behind = parseHex(backdrop) as Rgb;
    for (const text of ['zoe@claude1', '? for shortcuts', '- removed the old one']) {
      const color = rgbOf(screen.getByText(text).style.color);
      expect(contrast(color, behind), text).toBeGreaterThanOrEqual(4.45);
    }
  });
});
