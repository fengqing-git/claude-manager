// The guide lines of the conversation list, as Claude Desktop draws them: one thin line runs down
// from under a conversation's icon, along the left of all its sub-sessions, and only at the last
// one turns with a rounded elbow toward its title. The list renders one row after another, so
// every row draws its own share of the lines: what passes through it, and its own elbow.
import type { Linked, TreeNode } from './conversationTree';

/** Rows deeper than this sit no further in; `aria-level` still says how deep they are. */
export const DEPTH_CAP = 4;

/** The row's measures in CSS pixels, shared with ConversationRow.module.css. */
export const ROW_GEOMETRY = {
  height: 30,
  /** Where the icon starts in a top-level row. */
  inset: 10,
  icon: 14,
  /** Between the icon and the title: the row's flex gap. */
  iconGap: 8,
  indent: 16,
  radius: 5,
  /** How far past a sub-session's title start the line to its own sub-sessions runs. */
  lineInset: 3,
  /** Room left between a line and the icon or title it meets. */
  gap: 2,
  /** Room left between an elbow and the title it turns toward. */
  elbowGap: 4,
} as const;

/**
 * One line through a row. Line `n` carries the sub-sessions of a level-`n` conversation; past
 * the cap, deeper ones share the last line, as their rows share the last indent.
 */
export interface GuideLine {
  /** The line comes in from the row above. */
  top: boolean;
  /** The line goes on to the row below. */
  bottom: boolean;
  /** The line turns toward this row's title: the row is the last of its parent's. */
  elbow: boolean;
}

export interface RowGuides {
  /** The row's level, up to the cap. */
  column: number;
  /** Lines 1 to `lineOf(column)`, the last carrying the row's own sub-sessions. */
  lines: GuideLine[];
}

interface Ancestor {
  column: number;
  isLast: boolean;
}

export const columnOf = (level: number) => Math.min(level, DEPTH_CAP);

/** The line that carries the sub-sessions of a row in `column`. */
export const lineOf = (column: number) => Math.min(column, DEPTH_CAP - 1);

/** Where a row's title starts: a sub-session's lines up with its parent's, then goes further in. */
export const titleStart = (column: number) =>
  ROW_GEOMETRY.inset +
  ROW_GEOMETRY.icon +
  ROW_GEOMETRY.iconGap +
  ROW_GEOMETRY.indent * Math.max(0, column - 2);

/** Where a row's first part starts: the icon at the top level, the title below it. */
export const contentStart = (column: number) =>
  column === 1 ? ROW_GEOMETRY.inset : titleStart(column);

/**
 * Where line `line` runs, on the half pixel so it stays one sharp pixel wide on any display: down
 * the middle of a top-level icon, or a little in from a sub-session's title.
 */
export const lineX = (line: number) =>
  (line === 1
    ? ROW_GEOMETRY.inset + ROW_GEOMETRY.icon / 2
    : titleStart(line) + ROW_GEOMETRY.lineInset) + 0.5;

/** How far a row's lines reach from its leading edge: its elbow, or its own line. */
export const linesWidth = (column: number) =>
  Math.max(titleStart(column), Math.ceil(lineX(lineOf(column))) + 1);

/**
 * The lines of every row on screen. `isOpen` tells whether a conversation shows its sub-sessions;
 * rows under one that does not are not on screen and get none.
 */
export function guidesOf<T extends Linked>(
  roots: readonly TreeNode<T>[],
  isOpen: (id: string) => boolean,
): Map<string, RowGuides> {
  const guides = new Map<string, RowGuides>();
  const walk = (nodes: readonly TreeNode<T>[], path: readonly Ancestor[]) => {
    nodes.forEach((node, index) => {
      const isLast = index === nodes.length - 1;
      const column = columnOf(node.level);
      const lines = Array.from({ length: lineOf(column) }, () => ({
        top: false,
        bottom: false,
        elbow: false,
      }));
      path.forEach((ancestor, depth) => {
        const line = lines[lineOf(ancestor.column) - 1] as GuideLine;
        const next = path[depth + 1];
        if (!next) {
          // The parent's line: on past this row to the next sub-session, or round into its last.
          line.top = true;
          if (isLast) line.elbow = true;
          else line.bottom = true;
        } else if (!next.isLast) {
          // An ancestor's line goes past this row on its way to a later sub-session.
          line.top = true;
          line.bottom = true;
        }
      });
      const isShowingChildren = node.children.length > 0 && isOpen(node.tab.id);
      if (isShowingChildren) (lines[lineOf(column) - 1] as GuideLine).bottom = true;
      guides.set(node.tab.id, { column, lines });
      if (isShowingChildren) walk(node.children, [...path, { column, isLast }]);
    });
  };
  walk(roots, []);
  return guides;
}

/**
 * The row's lines as one SVG path, in the row's own pixels: y runs from -1 (the list's 1px gap
 * above the row) to the row's height. The elbow's run sits on the half pixel too, a hair under
 * the title's middle, which the eye can't see.
 */
export function guidePath({ column, lines }: RowGuides): string {
  const { height, icon, radius, gap, elbowGap } = ROW_GEOMETRY;
  const middle = height / 2 + 0.5;
  const under = (height + icon) / 2 + gap;
  const end = titleStart(column) - elbowGap;
  return lines
    .map((line, index) => {
      const x = lineX(index + 1);
      // The row's own line starts under its icon or title, unless the cap merged it into one
      // that comes in from above.
      if (index + 1 === column) return line.bottom ? `M${x} ${under}V${height}` : '';
      if (line.elbow) {
        const bend = middle - radius;
        const elbow = `M${x} -1V${bend}A${radius} ${radius} 0 0 0 ${x + radius} ${middle}H${end}`;
        return line.bottom ? `${elbow}M${x} ${bend}V${height}` : elbow;
      }
      return line.top ? `M${x} -1V${line.bottom ? height : middle}` : '';
    })
    .join('');
}
