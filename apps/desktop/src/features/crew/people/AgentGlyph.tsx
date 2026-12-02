import { Cpu } from 'lucide-react';
import type { AgentCli, HostAgentKind } from '@/ipc/types';
import { useResolvedTheme } from '@/lib/useResolvedTheme';
import { classNames } from '@/ui/classNames';
import styles from './AgentGlyph.module.css';
import { monogram } from './agentKind';
import antigravity from './icons/antigravity.png';
import claudeCode from './icons/claude-code.png';
import codexDark from './icons/codex-dark.png';
import codexLight from './icons/codex-light.png';
import gemini from './icons/gemini.png';

type AppIcon = { light: string; dark: string };

/** Each product's own app icon, so it reads the way it does in the Dock. */
const APP_ICONS: Partial<Record<HostAgentKind, AppIcon>> = {
  codex: { light: codexLight, dark: codexDark },
  claude_code: { light: claudeCode, dark: claudeCode },
  gemini: { light: gemini, dark: gemini },
  antigravity: { light: antigravity, dark: antigravity },
};

/**
 * An agent on this computer, beside an account's avatar: its app's own icon, a plain tile with
 * the first letter of a catalog CLI's name (its logo is not ours to ship), or a plain mark for a
 * program of the user's own. Decorative.
 */
export function AgentGlyph({
  kind,
  cli,
  size = 'small',
  className,
}: {
  kind: HostAgentKind | null;
  /** Which catalog CLI, for `cli`. */
  cli?: AgentCli | null;
  size?: 'tiny' | 'small' | 'medium' | 'large';
  className?: string;
}) {
  const theme = useResolvedTheme();
  const icon = kind ? APP_ICONS[kind] : undefined;
  const letter = kind === 'cli' && cli ? monogram(cli.name) : null;
  return (
    <span
      className={classNames(styles.glyph, className)}
      data-kind={kind ?? 'custom'}
      data-size={size}
      data-app={icon ? true : undefined}
      aria-hidden="true"
    >
      {icon ? (
        <img className={styles.app} src={icon[theme]} alt="" draggable={false} />
      ) : letter ? (
        // Drawn, not typeset: the tile then sits on a line exactly as an app icon does.
        <svg className={styles.letter} viewBox="0 0 100 100" aria-hidden="true">
          <text x="50" y="53" textAnchor="middle" dominantBaseline="central">
            {letter}
          </text>
        </svg>
      ) : (
        <Cpu />
      )}
    </span>
  );
}
