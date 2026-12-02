import { type LucideIcon, SquareTerminal } from 'lucide-react';
import { DesktopAppIcon } from '@/features/accounts/desktop/desktopIcon';
import type { ClaudeEngine } from '@/ipc/types';

/** 「CLI」 and 「桌面版」 at a glance, the same wherever an engine is named. */
export const ENGINE_GLYPHS: Record<ClaudeEngine, LucideIcon> = {
  cli: SquareTerminal,
  desktop: DesktopAppIcon,
};
