// A search over the list: what it looks in, the rows it leaves, and the first one it found.
import type { ProjectName } from './projectPaths';
import type { RowTitle } from './rowTitles';
import { filterTree, firstFound, searchable } from './sidebarFilter';
import type { ProjectGroup, SidebarNode, SidebarTree } from './sidebarTree';

/** What the rows say, which is what a search looks in. */
export interface SearchedTexts {
  titles: ReadonlyMap<string, RowTitle>;
  names: ReadonlyMap<string, ProjectName>;
  isThisComputer(path: string): boolean;
  thisComputer: string;
}

export interface SearchResult {
  /** What the search leaves; everything without one. */
  shown: SidebarTree;
  /**
   * The first row found as the list shows them, its projects `arranged` and what is folded away
   * left out; null when there is none.
   */
  first(
    arranged: (projects: readonly ProjectGroup[]) => ProjectGroup[],
    isOpen: (rowKey: string) => boolean,
  ): string | null;
}

export function searchTree(tree: SidebarTree, query: string, texts: SearchedTexts): SearchResult {
  const wanted = searchable(query.trim());
  if (!wanted) return { shown: tree, first: () => null };
  const { titles, names } = texts;
  // A project is found by its name, or by its name with the folders that tell it apart.
  const projectNames = (path: string): string[] => {
    if (texts.isThisComputer(path)) return [texts.thisComputer];
    const name = names.get(path);
    if (!name) return [path];
    return name.hint ? [name.name, `${name.name} ${name.hint}`] : [name.name];
  };
  const matches = (node: SidebarNode) => {
    if (node.kind === 'chatTask') return searchable(node.task.title).includes(wanted);
    if (node.kind === 'chatTasksMore') return false;
    const title = titles.get(node.key);
    const prompt = node.kind === 'conversation' ? (node.indexed?.prompt ?? '') : '';
    return searchable(`${title?.title ?? ''}\n${prompt}\n${title?.place ?? ''}`).includes(wanted);
  };
  const projectMatches = (project: ProjectGroup) =>
    projectNames(project.path).some((name) => searchable(name) === wanted);
  const shown = filterTree(tree, matches, projectMatches);
  return {
    shown,
    first: (arranged, isOpen) =>
      firstFound({ ...shown, projects: arranged(shown.projects) }, matches, projectMatches, isOpen),
  };
}
