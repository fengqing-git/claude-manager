import {
  Bot,
  CornerDownRight,
  FilePenLine,
  FilePlus2,
  FileText,
  FolderSearch,
  Globe,
  Handshake,
  type LucideIcon,
  Plug,
  Search,
  Sparkles,
  SquareTerminal,
  Wrench,
} from 'lucide-react';
import { isCrewCall } from '../crew/isCrewCall';
import { SWITCH_TOOL } from '../subSession/switchCall';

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
  [SWITCH_TOOL]: CornerDownRight,
};

/** The small picture at the head of a call's row. */
export function toolIcon(tool: string): LucideIcon {
  if (isCrewCall(tool)) return Handshake;
  return ICONS[tool] ?? (tool.startsWith('mcp__') ? Plug : Wrench);
}
