import { useMemo } from 'react';
import type { FileTarget } from './fileLinks';
import styles from './Markdown.module.css';
import { type Block, parseBlocks } from './markdown/blocks';
import { CodeBlock } from './markdown/CodeBlock';
import { InlineContent, type LinkHandlers } from './markdown/InlineContent';
import { TaskMark } from './markdown/TaskMark';

// A small reader for what models write: headings, lists, quotes, tables, fenced code, and inline
// code, bold, italic and links. Text from Linux stays text: nothing is parsed as HTML. Only
// http(s) addresses become links, and file paths become buttons that ask to open the file.

export type { LinkHandlers };

interface Context {
  links: LinkHandlers;
  onCopy?: (text: string) => void;
}

function Blocks({ blocks, context }: { blocks: readonly Block[]; context: Context }) {
  return blocks.map((block, index) => (
    // biome-ignore lint/suspicious/noArrayIndexKey: blocks only grow at the end as text streams.
    <BlockView key={index} block={block} context={context} />
  ));
}

function BlockView({ block, context }: { block: Block; context: Context }) {
  const { links } = context;
  switch (block.kind) {
    case 'heading': {
      const Tag = `h${block.level + 2}` as 'h3' | 'h4' | 'h5';
      return (
        <Tag className={styles[`heading${block.level}`]}>
          <InlineContent text={block.text} links={links} />
        </Tag>
      );
    }
    case 'code':
      return <CodeBlock language={block.language} text={block.text} onCopy={context.onCopy} />;
    case 'list': {
      const items = block.items.map((item, position) => {
        const isDone = block.tasks?.[position] ?? null;
        return (
          // biome-ignore lint/suspicious/noArrayIndexKey: items only grow at the end.
          <li key={position} className={isDone === null ? undefined : styles.task}>
            {isDone !== null && <TaskMark isDone={isDone} />}
            <Blocks blocks={item} context={context} />
          </li>
        );
      });
      return block.ordered ? (
        <ol className={styles.list} start={block.start === 1 ? undefined : block.start}>
          {items}
        </ol>
      ) : (
        <ul className={styles.list}>{items}</ul>
      );
    }
    case 'quote':
      return (
        <blockquote className={styles.quote}>
          <Blocks blocks={block.blocks} context={context} />
        </blockquote>
      );
    case 'table':
      return (
        <div className={styles.tableWrap}>
          <table className={styles.table}>
            <thead>
              <tr>
                {block.head.map((cell, position) => (
                  // biome-ignore lint/suspicious/noArrayIndexKey: columns have no identity.
                  <th key={position} data-align={block.aligns?.[position] ?? undefined}>
                    <InlineContent text={cell} links={links} isCell />
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {block.rows.map((row, rowIndex) => (
                // biome-ignore lint/suspicious/noArrayIndexKey: rows only grow at the end.
                <tr key={rowIndex}>
                  {row.map((cell, position) => (
                    // biome-ignore lint/suspicious/noArrayIndexKey: columns have no identity.
                    <td key={position} data-align={block.aligns?.[position] ?? undefined}>
                      <InlineContent text={cell} links={links} isCell />
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      );
    case 'rule':
      return <hr className={styles.rule} />;
    case 'paragraph':
      return (
        <p className={styles.paragraph}>
          <InlineContent text={block.text} links={links} />
        </p>
      );
  }
}

export function Markdown({
  text,
  onLink,
  onPath,
  onCopy,
  isSecureOnly,
}: {
  text: string;
  onLink: (url: string) => void;
  onPath?: (target: FileTarget) => void;
  onCopy?: (text: string) => void;
  /** Only https addresses become links, for text written by people outside this computer. */
  isSecureOnly?: boolean;
}) {
  const context = useMemo<Context>(
    () => ({
      links: { onLink, ...(onPath && { onPath }), ...(isSecureOnly && { isSecureOnly }) },
      onCopy,
    }),
    [onLink, onPath, onCopy, isSecureOnly],
  );
  const blocks = useMemo(() => parseBlocks(text), [text]);
  return (
    <div className={styles.markdown}>
      <Blocks blocks={blocks} context={context} />
    </div>
  );
}
