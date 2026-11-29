import { useTranslation } from 'react-i18next';
import { isWindows } from '@/lib/platform';
import { EdgeResizer } from '@/ui/EdgeResizer';
import { focusSidebarToggle } from './SidebarToggle';
import type { SidebarSize } from './sidebarSize';
import { SIDEBAR_WIDTHS } from './uiPreferences';

export interface SidebarResizerProps {
  /** The sidebar's size as it shows now, including a drag in progress. */
  size: SidebarSize;
  /** The sidebar it resizes. */
  controls: string;
  /** A drag is in progress. */
  isResizing: boolean;
  /** While dragging, at most once a frame; `null` when the drag ends or is cancelled. */
  onPreview: (size: SidebarSize | null) => void;
  /** A size chosen by dragging, with the keys, or by double-clicking (`null`: the default). */
  onChange: (size: SidebarSize, width: number | null) => void;
}

/** The gap right of the sidebar, as an `EdgeResizer` in the sidebar's widths and words. */
export function SidebarResizer({
  size,
  controls,
  isResizing,
  onPreview,
  onChange,
}: SidebarResizerProps) {
  const { t } = useTranslation();
  return (
    <EdgeResizer
      size={size}
      limits={SIDEBAR_WIDTHS}
      controls={controls}
      isResizing={isResizing}
      words={{
        name: t('nav.resizeSidebar'),
        hint: t('nav.resizeSidebarHint'),
        keys: t(isWindows() ? 'nav.windows.resizeSidebarKeys' : 'nav.resizeSidebarKeys'),
        value: (shown) =>
          shown.collapsed ? t('nav.sidebarHidden') : t('nav.sidebarWidth', { width: shown.width }),
      }}
      onPreview={onPreview}
      onChange={onChange}
      // The edge leaves with the sidebar; focus goes to the toggle that brings both back.
      onHiddenByKey={() => focusSidebarToggle(true)}
    />
  );
}
