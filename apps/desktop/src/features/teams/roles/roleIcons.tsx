import {
  BookOpen,
  Bug,
  ChartColumn,
  CircleCheckBig,
  ClipboardList,
  Code,
  Eye,
  FileText,
  Flag,
  FlaskConical,
  Gauge,
  Languages,
  Layers,
  type LucideIcon,
  Megaphone,
  PenTool,
  Search,
  Server,
  ShieldCheck,
} from 'lucide-react';
import type { TeamRoleIcon } from '@/ipc/types';

/** Every built-in role picture, in the order a picker offers them. */
export const ROLE_ICONS: Readonly<Record<TeamRoleIcon, LucideIcon>> = {
  lead: Flag,
  research: Search,
  product: ClipboardList,
  architecture: Layers,
  design: PenTool,
  code: Code,
  review: Eye,
  test: FlaskConical,
  debug: Bug,
  acceptance: CircleCheckBig,
  operations: Server,
  docs: FileText,
  security: ShieldCheck,
  performance: Gauge,
  data: ChartColumn,
  translate: Languages,
  writing: BookOpen,
  marketing: Megaphone,
};

export const ROLE_ICON_NAMES = Object.keys(ROLE_ICONS) as TeamRoleIcon[];

/** One built-in role picture, drawn in the current color. Decorative. */
export function RoleIconGlyph({
  icon,
  size = 16,
  className,
}: {
  icon: TeamRoleIcon;
  size?: number;
  className?: string;
}) {
  const Glyph = ROLE_ICONS[icon] ?? Flag;
  return <Glyph size={size} strokeWidth={1.85} className={className} aria-hidden="true" />;
}
