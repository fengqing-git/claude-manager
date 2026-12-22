import { Component, type ReactNode } from 'react';
import type { NoticeShell } from '../shell/shell';

interface PileBoundaryProps {
  shell: NoticeShell;
  /** What is drawn; something else is another try. */
  of: unknown;
  children: ReactNode;
}

interface PileBoundaryState {
  of: unknown;
  hasFailed: boolean;
}

/**
 * Should drawing the cards ever fail, the corner of the screen is not left to a window that shows
 * nothing and still takes the clicks: the shell puts it away until there is something else to draw.
 */
export class PileBoundary extends Component<PileBoundaryProps, PileBoundaryState> {
  override state: PileBoundaryState = { of: this.props.of, hasFailed: false };

  static getDerivedStateFromProps(
    { of }: PileBoundaryProps,
    state: PileBoundaryState,
  ): PileBoundaryState | null {
    return of === state.of ? null : { of, hasFailed: false };
  }

  static getDerivedStateFromError(): Partial<PileBoundaryState> {
    return { hasFailed: true };
  }

  override componentDidCatch(): void {
    this.props.shell.keyboard(false);
    this.props.shell.layout([]);
  }

  override render(): ReactNode {
    return this.state.hasFailed ? null : this.props.children;
  }
}
