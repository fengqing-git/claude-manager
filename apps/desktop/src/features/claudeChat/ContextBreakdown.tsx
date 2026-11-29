import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import styles from './ContextBreakdown.module.css';
import { formatTokens } from './format';
import type { ContextCategory } from './protocol';

/** Each kind of content keeps its color wherever it shows; its slot follows the CLI's order. */
const KNOWN = {
  'system prompt': { key: 'systemPrompt', series: 1 },
  'system tools': { key: 'systemTools', series: 2 },
  'mcp tools': { key: 'mcpTools', series: 3 },
  'mcp server instructions': { key: 'mcpInstructions', series: 4 },
  'custom agents': { key: 'customAgents', series: 5 },
  'memory files': { key: 'memoryFiles', series: 6 },
  skills: { key: 'skills', series: 7 },
  messages: { key: 'messages', series: 8 },
} as const;

function knownOf(name: string) {
  return KNOWN[name.toLowerCase() as keyof typeof KNOWN] as
    | (typeof KNOWN)[keyof typeof KNOWN]
    | undefined;
}

/** What fills the context: one thin bar of the parts, then each part on its own line. */
export function ContextBreakdown({ categories }: { categories: readonly ContextCategory[] }) {
  const { t } = useTranslation();
  const [active, setActive] = useState<string | null>(null);
  const parts = categories
    .filter((category) => category.kind === 'used' && category.tokens > 0)
    .map((category) => {
      const known = knownOf(category.name);
      return {
        id: category.name,
        tokens: category.tokens,
        series: known?.series,
        label: known ? t(`chat.context.${known.key}`) : category.name,
      };
    });
  if (parts.length === 0) return null;
  const summary = parts.map((part) => `${part.label} ${formatTokens(part.tokens)}`).join('、');
  const dim = (id: string) => (active !== null && active !== id) || undefined;
  return (
    <div className={styles.breakdown}>
      <div className={styles.bar} role="img" aria-label={summary}>
        {parts.map((part) => (
          // biome-ignore lint/a11y/noStaticElementInteractions: a pointer-only highlight; the bar's name says the same.
          <span
            key={part.id}
            className={styles.part}
            data-series={part.series}
            data-dim={dim(part.id)}
            style={{ flexGrow: part.tokens }}
            title={`${part.label} ${formatTokens(part.tokens)}`}
            onMouseEnter={() => setActive(part.id)}
            onMouseLeave={() => setActive(null)}
          />
        ))}
      </div>
      <ul className={styles.legend}>
        {parts.map((part) => (
          <li
            key={part.id}
            className={styles.row}
            data-dim={dim(part.id)}
            onMouseEnter={() => setActive(part.id)}
            onMouseLeave={() => setActive(null)}
          >
            <span className={styles.swatch} data-series={part.series} aria-hidden="true" />
            <span className={styles.name} title={part.label}>
              {part.label}
            </span>
            <span className={styles.tokens}>{formatTokens(part.tokens)}</span>
          </li>
        ))}
      </ul>
    </div>
  );
}
