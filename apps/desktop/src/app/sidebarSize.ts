import * as edge from '@/ui/edgeSize';
import { SIDEBAR_WIDTHS } from './uiPreferences';

export type SidebarSize = edge.EdgeSize;

export const shownWidth = edge.shownWidth;

/** `edge.sizeForDrag` within the sidebar's widths. */
export function sizeForDrag(raw: number, start: SidebarSize): SidebarSize {
  return edge.sizeForDrag(raw, start, SIDEBAR_WIDTHS);
}

/** `edge.sizeForKey` within the sidebar's widths. */
export function sizeForKey(key: string, shiftKey: boolean, size: SidebarSize): SidebarSize | null {
  return edge.sizeForKey(key, shiftKey, size, SIDEBAR_WIDTHS);
}
