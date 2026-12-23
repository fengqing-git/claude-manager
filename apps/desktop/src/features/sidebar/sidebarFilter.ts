// Narrowing the sidebar: a search keeps the rows that match and the rows they hang under, and a
// project shows its first rows until the person asks for more.
import {
  type ProjectGroup,
  projectRowKey,
  type SidebarNode,
  type SidebarTree,
} from './sidebarTree';

/** The text a search looks in: lower case, one form of each character. */
export function searchable(text: string): string {
  return text.normalize('NFKC').toLocaleLowerCase();
}

/** Where `query` appears in `text`, for marking it; null when it does not. */
export function findMatch(text: string, query: string): { start: number; end: number } | null {
  const wanted = searchable(query.trim());
  if (!wanted) return null;
  // Normalizing can change lengths; mark only when it did not.
  const folded = searchable(text);
  if (folded.length !== text.length) return null;
  const start = folded.indexOf(wanted);
  return start < 0 ? null : { start, end: start + wanted.length };
}

function keep(node: SidebarNode, matches: (node: SidebarNode) => boolean): SidebarNode | null {
  const children = node.children.flatMap((child) => keep(child, matches) ?? []);
  if (children.length === 0 && !matches(node)) return null;
  return { ...node, children } as SidebarNode;
}

/** Only the rows `matches` keeps, with the rows they hang under; empty projects go. */
export function filterTree(
  tree: SidebarTree,
  matches: (node: SidebarNode) => boolean,
  projectMatches: (project: ProjectGroup) => boolean,
): SidebarTree {
  const pinned = tree.pinned.flatMap((node) => {
    const kept = keep(node, matches);
    return kept?.kind === 'conversation' ? [kept] : [];
  });
  const projects = tree.projects.flatMap((project) => {
    // A project found by its name shows everything in it.
    if (projectMatches(project)) return [project];
    const roots = project.roots.flatMap((node) => keep(node, matches) ?? []);
    return roots.length > 0 ? [{ ...project, roots }] : [];
  });
  return { ...tree, pinned, projects };
}

/**
 * The first row a search found, in the order they show: one kept only for a row under it is not
 * it, a project found by its name has all its rows found, and what a row that is not `isOpen`
 * folds away is not shown.
 */
export function firstFound(
  shown: SidebarTree,
  matches: (node: SidebarNode) => boolean,
  projectMatches: (project: ProjectGroup) => boolean,
  isOpen: (rowKey: string) => boolean = () => true,
): string | null {
  const within = (nodes: readonly SidebarNode[]): string | null => {
    for (const node of nodes) {
      if (matches(node)) return node.key;
      const key = isOpen(node.key) ? within(node.children) : null;
      if (key !== null) return key;
    }
    return null;
  };
  const pinned = within(shown.pinned);
  if (pinned !== null) return pinned;
  for (const project of shown.projects) {
    if (!isOpen(projectRowKey(project.key))) continue;
    const key = projectMatches(project) ? (project.roots[0]?.key ?? null) : within(project.roots);
    if (key !== null) return key;
  }
  return null;
}

export interface Page {
  shown: SidebarNode[];
  /** How many more there are. */
  hidden: number;
}

/**
 * The first `limit` rows, and any later one `stays` keeps in sight (one running, on screen or
 * with news), after them in their order.
 */
export function pageOf(
  roots: readonly SidebarNode[],
  limit: number,
  stays: (node: SidebarNode) => boolean,
): Page {
  if (roots.length <= limit) return { shown: [...roots], hidden: 0 };
  const shown = roots.filter((node, index) => index < limit || stays(node));
  return { shown, hidden: roots.length - shown.length };
}

/** Rows a project shows before 「顯示更多」; more while searching, where only matches are left. */
export const PAGE = 8;
export const SEARCH_PAGE = 25;
const PAGE_STEP = 20;

/** Where a project's own page size is kept: a search pages on its own. */
export function moreKey(project: string, isSearching: boolean): string {
  return isSearching ? `search:${project}` : project;
}

/** The page size a project starts at. */
export const firstPage = (isSearching: boolean) => (isSearching ? SEARCH_PAGE : PAGE);

/**
 * The next page size: one step more, or back to the first once everything shows, `hidden` being
 * none, whether for the page's size or for the rows that stay in sight past it.
 */
export function nextPage(limit: number, hidden: number, isSearching: boolean): number {
  return hidden === 0 ? firstPage(isSearching) : limit + PAGE_STEP;
}
