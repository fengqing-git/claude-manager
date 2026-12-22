import { Fragment, type ReactNode, useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import { type FileTarget, fileTarget, webUrl } from '../fileLinks';
import styles from '../Markdown.module.css';
import { type Inline, parseInline } from './inline';

export interface LinkHandlers {
  onLink: (url: string) => void;
  /** Without it, paths stay text. */
  onPath?: (target: FileTarget) => void;
  /** Only https addresses become links; any other stays text. */
  isSecureOnly?: boolean;
}

/** The address when it may be a link here. */
function linkable(url: string | null, links: LinkHandlers): string | null {
  if (url === null || !links.isSecureOnly) return url;
  return new URL(url).protocol === 'https:' ? url : null;
}

const PATH =
  /(?:~\/|\.{1,2}\/|\/)?[\p{L}\p{N}_@+.-]+(?:\/[\p{L}\p{N}_@+.-]+)+(?::\d{1,7}(?::\d{1,5})?|#L\d{1,7})?/gu;
/** A path that starts inside a word, such as the end of `a.b/c.md`, is not one. */
const WORD_BEFORE = /[\p{L}\p{N}_/.@:~-]/u;
const AFTER_SEPARATOR = /(?<=[/\\])/;

/** Code and paths may break after a separator rather than inside a name. */
function breakable(text: string): ReactNode {
  const pieces = text.split(AFTER_SEPARATOR);
  if (pieces.length === 1) return text;
  return pieces.map((piece, index) => (
    // biome-ignore lint/suspicious/noArrayIndexKey: pieces of one fixed text.
    <Fragment key={index}>
      {index > 0 && <wbr />}
      {piece}
    </Fragment>
  ));
}

function WebLink({
  url,
  label,
  onLink,
}: {
  url: string;
  label: ReactNode;
  onLink: LinkHandlers['onLink'];
}) {
  return (
    <a
      className={styles.link}
      href={url}
      title={url}
      onClick={(event) => {
        event.preventDefault();
        onLink(url);
      }}
    >
      {label}
    </a>
  );
}

function FileLink({
  target,
  label,
  isCode,
  onPath,
}: {
  target: FileTarget;
  label: ReactNode;
  isCode: boolean;
  onPath: NonNullable<LinkHandlers['onPath']>;
}) {
  const { t } = useTranslation();
  const where = target.line === undefined ? target.path : `${target.path}:${target.line}`;
  return (
    <button
      type="button"
      className={isCode ? `${styles.fileLink} ${styles.inlineCode}` : styles.fileLink}
      title={t('chat.links.openFile', { path: where })}
      onClick={() => onPath(target)}
    >
      {label}
    </button>
  );
}

/** Stretches of characters a path can hold; only those with a slash get a closer look. */
const PATH_RUN = /[\p{L}\p{N}_@+.~/:#-]+/gu;
/** Chinese glued to the front of a path, as in `见docs/setup.md`, belongs to the sentence. */
const HAN_LEAD = /^\p{Script=Han}+(?=[^\p{Script=Han}/])/u;

/** Running text, with the files it names as buttons when there is somewhere to open them. */
function plainText(text: string, onPath: LinkHandlers['onPath']): ReactNode[] {
  if (!onPath || !text.includes('/')) return [text];
  const parts: ReactNode[] = [];
  let position = 0;
  for (const run of text.matchAll(PATH_RUN)) {
    if (!run[0].includes('/')) continue;
    const lead = HAN_LEAD.exec(run[0])?.[0].length ?? 0;
    for (const match of run[0].slice(lead).matchAll(PATH)) {
      const at = run.index + lead + match.index;
      const candidate = match[0].replace(/[.-]+$/, '');
      const isRunStart = at === run.index + lead;
      const before = isRunStart && lead > 0 ? '' : text.charAt(at - 1);
      const target = WORD_BEFORE.test(before) ? null : fileTarget(candidate, { strict: true });
      if (!target) continue;
      if (at > position) parts.push(text.slice(position, at));
      parts.push(
        <FileLink
          key={at}
          target={target}
          label={breakable(candidate)}
          isCode={false}
          onPath={onPath}
        />,
      );
      position = at + candidate.length;
    }
  }
  if (position < text.length) parts.push(text.slice(position));
  return parts;
}

function codeNode(text: string, links: LinkHandlers, isInLink: boolean): ReactNode {
  const code = <code className={styles.inlineCode}>{breakable(text)}</code>;
  if (isInLink) return code;
  const url = linkable(webUrl(text), links);
  if (url) return <WebLink url={url} onLink={links.onLink} label={code} />;
  const target = links.onPath ? fileTarget(text, { strict: false }) : null;
  if (target && links.onPath) {
    return <FileLink target={target} label={breakable(text)} isCode onPath={links.onPath} />;
  }
  return code;
}

function nodeView(node: Inline, links: LinkHandlers, isInLink: boolean): ReactNode {
  switch (node.kind) {
    case 'text':
      return isInLink ? node.text : plainText(node.text, links.onPath);
    case 'code':
      return codeNode(node.text, links, isInLink);
    case 'url':
      return isInLink || !linkable(node.url, links) ? (
        node.url
      ) : (
        <WebLink url={node.url} onLink={links.onLink} label={breakable(node.url)} />
      );
    case 'break':
      return <br />;
    case 'strong':
      return <strong>{render(node.children, links, isInLink)}</strong>;
    case 'em':
      return <em>{render(node.children, links, isInLink)}</em>;
    case 'strike':
      return <s>{render(node.children, links, isInLink)}</s>;
    case 'link':
      return linkNode(node.destination, node.children, links, isInLink);
  }
}

function render(nodes: readonly Inline[], links: LinkHandlers, isInLink: boolean): ReactNode[] {
  return nodes.map((node, index) => (
    // biome-ignore lint/suspicious/noArrayIndexKey: pieces of one fixed text.
    <Fragment key={index}>{nodeView(node, links, isInLink)}</Fragment>
  ));
}

function linkNode(
  destination: string,
  children: readonly Inline[],
  links: LinkHandlers,
  isInLink: boolean,
): ReactNode {
  const label = render(children, links, true);
  if (isInLink) return label;
  const url = linkable(webUrl(destination), links);
  if (url) return <WebLink url={url} onLink={links.onLink} label={label} />;
  const target = links.onPath ? fileTarget(destination, { strict: false }) : null;
  if (target && links.onPath) {
    return <FileLink target={target} label={label} isCode={false} onPath={links.onPath} />;
  }
  return label;
}

export function InlineContent({
  text,
  links,
  isCell = false,
}: {
  text: string;
  links: LinkHandlers;
  /** A table's cell, where `<br>` starts a new line. */
  isCell?: boolean;
}) {
  const nodes = useMemo(() => parseInline(text, isCell), [text, isCell]);
  return <>{render(nodes, links, false)}</>;
}
