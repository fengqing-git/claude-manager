import {
  Bot,
  FilePenLine,
  FilePlus2,
  FileText,
  FolderSearch,
  Globe,
  Handshake,
  type LucideIcon,
  Plug,
  ScanSearch,
  Search,
  Sparkles,
  SquareTerminal,
  Wrench,
} from 'lucide-react';
import type { ToolChild } from '../chatModel';
import { isCrewCall } from '../crew/isCrewCall';

const ICONS: Readonly<Record<string, LucideIcon>> = {
  Bash: SquareTerminal,
  Read: FileText,
  Edit: FilePenLine,
  MultiEdit: FilePenLine,
  NotebookEdit: FilePenLine,
  Write: FilePlus2,
  Grep: Search,
  Glob: FolderSearch,
  WebFetch: Globe,
  WebSearch: Globe,
  ToolSearch: Search,
  Agent: Bot,
  Task: Bot,
  Skill: Sparkles,
};

/** The small picture at the head of a call's row. */
export function toolIcon(tool: string): LucideIcon {
  if (isCrewCall(tool)) return Handshake;
  return ICONS[tool] ?? (tool.startsWith('mcp__') ? Plug : Wrench);
}

/** A row of several calls: the picture they all share, as crew calls do, else a look around. */
export function groupIcon(tools: readonly ToolChild[]): LucideIcon {
  const first = tools[0]?.tool;
  if (first === undefined) return ScanSearch;
  const icon = toolIcon(first);
  return tools.every((tool) => toolIcon(tool.tool) === icon) ? icon : ScanSearch;
}
