// Runs before any script of every frame, and acts only in a plugin's page. It takes
// away WebRTC, which no CSP governs, and every way to make a nested frame, where a fresh blank
// page would bring an untouched RTCPeerConnection: no frame element can be made, parsed text
// loses its frames before any of the page's code can see them, and no frame can be put into
// the page. Everything used later is taken now, before the page can replace it.
(() => {
  const place = window.location;
  const isPluginPage =
    place.protocol === 'cmplugin:' ||
    (place.protocol === 'http:' && place.hostname === 'cmplugin.localhost');
  if (!isPluginPage) return;

  const { apply } = Reflect;
  const { create, defineProperty, getOwnPropertyDescriptor, getOwnPropertyNames } = Object;
  const XHTML = 'http://www.w3.org/1999/xhtml';
  const SVG = 'http://www.w3.org/2000/svg';
  const MATHML = 'http://www.w3.org/1998/Math/MathML';
  const SELECTOR = 'iframe,frame,frameset,object,embed,portal,fencedframe';
  const FRAMES = create(null);
  for (const name of ['iframe', 'frame', 'frameset', 'object', 'embed', 'portal', 'fencedframe']) {
    FRAMES[name] = true;
  }
  // Markup set inside these is text, so it makes no element.
  const RAW_TEXT = create(null);
  for (const name of [
    'script',
    'style',
    'textarea',
    'title',
    'xmp',
    'noembed',
    'noframes',
    'noscript',
  ]) {
    RAW_TEXT[name] = true;
  }

  const describe = (owner, name) => (owner ? getOwnPropertyDescriptor(owner, name) : undefined);
  const getter = (owner, name) => describe(owner, name).get;
  const nodeType = getter(Node.prototype, 'nodeType');
  const parentOf = getter(Node.prototype, 'parentNode');
  const ownerOf = getter(Node.prototype, 'ownerDocument');
  const firstChildOf = getter(Node.prototype, 'firstChild');
  const nextSiblingOf = getter(Node.prototype, 'nextSibling');
  const localName = getter(Element.prototype, 'localName');
  const namespaceOf = getter(Element.prototype, 'namespaceURI');
  const templateContent = getter(HTMLTemplateElement.prototype, 'content');
  const listLength = getter(NodeList.prototype, 'length');
  const listItem = NodeList.prototype.item;
  const removeElement = Element.prototype.remove;
  const insertBefore = Node.prototype.insertBefore;
  const appendChild = Node.prototype.appendChild;
  const replaceWith = Element.prototype.replaceWith;
  const makeElement = Document.prototype.createElement;
  const makeFragment = Document.prototype.createDocumentFragment;
  const setInnerHTML = describe(Element.prototype, 'innerHTML').set;
  const lowerCase = String.prototype.toLowerCase;
  const indexOf = String.prototype.indexOf;
  const lastIndexOf = String.prototype.lastIndexOf;
  const slice = String.prototype.slice;
  const toText = String;
  const stopEvent = Event.prototype.stopImmediatePropagation;
  const eventTarget = getter(Event.prototype, 'target');
  const recordNodes = getter(MutationRecord.prototype, 'addedNodes');
  const page = document;
  const queries = create(null);
  queries[1] = Element.prototype.querySelectorAll;
  queries[9] = Document.prototype.querySelectorAll;
  queries[11] = DocumentFragment.prototype.querySelectorAll;
  const replacers = create(null);
  replacers[1] = Element.prototype.replaceChildren;
  replacers[11] = DocumentFragment.prototype.replaceChildren;

  const refuse = (what) => {
    throw new DOMException(`${what} is not available in a plugin page`, 'NotSupportedError');
  };
  const kindOf = (node) => {
    try {
      return apply(nodeType, node, []);
    } catch {
      return 0;
    }
  };
  const nameOf = (node) => (kindOf(node) === 1 ? apply(localName, node, []) : '');
  const isFrameName = (name) => FRAMES[apply(lowerCase, toText(name), [])] === true;
  const isFrame = (node) => FRAMES[nameOf(node)] === true;
  const textOf = (value) => (value === null ? '' : toText(value));
  const hasMarkup = (text) => apply(indexOf, text, ['<']) !== -1;

  // Removes the frames below `node`, a template's content included; how many it found.
  const purge = (node) => {
    const kind = kindOf(node);
    const query = queries[kind];
    if (!query) return 0;
    if (isFrame(node)) {
      apply(removeElement, node, []);
      return 1;
    }
    let found = 0;
    const frames = apply(query, node, [SELECTOR]);
    for (let index = apply(listLength, frames, []) - 1; index >= 0; index -= 1) {
      apply(removeElement, apply(listItem, frames, [index]), []);
      found += 1;
    }
    const templates = apply(query, node, ['template']);
    for (let index = apply(listLength, templates, []) - 1; index >= 0; index -= 1) {
      found += purge(apply(templateContent, apply(listItem, templates, [index]), []));
    }
    if (nameOf(node) === 'template') found += purge(apply(templateContent, node, []));
    return found;
  };
  // Text parsed where nothing runs and nothing loads, a template's content, as it would be
  // inside `context` (SVG and MathML read tags their own way); its frames removed.
  const parseInert = (html, context) => {
    const space = kindOf(context) === 1 ? apply(namespaceOf, context, []) : XHTML;
    const wrapper = space === SVG ? 'svg' : space === MATHML ? 'math' : null;
    const template = apply(makeElement, page, ['template']);
    apply(setInnerHTML, template, [wrapper ? `<${wrapper}>${html}</${wrapper}>` : html]);
    const content = apply(templateContent, template, []);
    purge(content);
    if (!wrapper) return content;
    const holder = apply(firstChildOf, content, []);
    const fragment = apply(makeFragment, page, []);
    if (nameOf(holder) !== wrapper) return fragment;
    for (
      let child = apply(firstChildOf, holder, []);
      child;
      child = apply(firstChildOf, holder, [])
    ) {
      apply(appendChild, fragment, [child]);
    }
    return fragment;
  };
  // Whether text set on `node` is parsed in the page, where custom elements react to it.
  const parsesInPage = (node, html) =>
    hasMarkup(html) && apply(ownerOf, node, []) === page && RAW_TEXT[nameOf(node)] !== true;

  const replace = (owner, name, make) => {
    const found = describe(owner, name);
    if (found && typeof found.value === 'function') {
      defineProperty(owner, name, { ...found, value: make(found.value) });
    }
  };
  const replaceSetter = (owner, name, make) => {
    const found = describe(owner, name);
    if (found && typeof found.set === 'function') {
      defineProperty(owner, name, { ...found, set: make(found.set) });
    }
  };
  const remove = (owner, name) => {
    if (describe(owner, name)) delete owner[name];
  };

  // WebRTC itself.
  for (const name of getOwnPropertyNames(window)) {
    if (/^(webkit)?RTC/.test(name)) delete window[name];
  }

  // No frame element can be made.
  replace(
    Document.prototype,
    'createElement',
    (original) =>
      function createElement(name, options) {
        const text = toText(name);
        if (isFrameName(text)) refuse(`<${text}>`);
        return apply(original, this, [text, options]);
      },
  );
  replace(
    Document.prototype,
    'createElementNS',
    (original) =>
      function createElementNS(namespace, qualifiedName, options) {
        const space = namespace === null || namespace === undefined ? null : toText(namespace);
        const text = toText(qualifiedName);
        const local = apply(slice, text, [apply(lastIndexOf, text, [':']) + 1]);
        if (space === XHTML && isFrameName(local)) refuse(`<${local}>`);
        return apply(original, this, [space, text, options]);
      },
  );
  replace(
    window.CustomElementRegistry?.prototype,
    'define',
    (original) =>
      function define(name, definition, options) {
        const base = options === null || options === undefined ? undefined : options.extends;
        if (base === undefined) return apply(original, this, [name, definition]);
        const text = toText(base);
        if (isFrameName(text)) refuse(`<${text}>`);
        return apply(original, this, [name, definition, { extends: text }]);
      },
  );
  for (const owner of [Element.prototype, window.ShadowRoot?.prototype]) {
    remove(owner, 'setHTML');
    remove(owner, 'setHTMLUnsafe');
  }
  remove(window, 'XSLTProcessor');
  for (const name of ['write', 'writeln']) {
    replace(Document.prototype, name, () => () => refuse(`document.${name}`));
  }
  replace(
    Document.prototype,
    'execCommand',
    (original) =>
      function execCommand(command, ...rest) {
        const text = toText(command);
        if (apply(lowerCase, text, []) === 'inserthtml') refuse('insertHTML');
        const result = apply(original, this, [text, rest[0], rest[1]]);
        purge(this);
        return result;
      },
  );

  // Text becomes elements only after its frames are gone.
  for (const owner of [Element.prototype, window.ShadowRoot?.prototype]) {
    replaceSetter(
      owner,
      'innerHTML',
      (original) =>
        function innerHTML(value) {
          const html = textOf(value);
          if (!parsesInPage(this, html) || nameOf(this) === 'template') {
            apply(original, this, [html]);
            purge(this);
            return;
          }
          apply(replacers[kindOf(this)], this, [parseInert(html, this)]);
        },
    );
  }
  replaceSetter(
    Element.prototype,
    'outerHTML',
    (original) =>
      function outerHTML(value) {
        const html = textOf(value);
        const parent = apply(parentOf, this, []);
        if (!parent || kindOf(parent) === 9 || !parsesInPage(parent, html)) {
          apply(original, this, [html]);
          if (parent) purge(parent);
          return;
        }
        apply(replaceWith, this, [parseInert(html, parent)]);
      },
  );
  replace(
    Element.prototype,
    'insertAdjacentHTML',
    (original) =>
      function insertAdjacentHTML(position, value) {
        const where = apply(lowerCase, toText(position), []);
        const html = toText(value);
        const parent = apply(parentOf, this, []);
        const isOutside = where === 'beforebegin' || where === 'afterend';
        const target = isOutside ? parent : this;
        const isKnown = isOutside || where === 'afterbegin' || where === 'beforeend';
        if (!isKnown || !target || kindOf(target) === 9 || !parsesInPage(target, html)) {
          const result = apply(original, this, [where, html]);
          purge(this);
          if (parent) purge(parent);
          return result;
        }
        const content = parseInert(html, target);
        if (where === 'beforebegin') apply(insertBefore, parent, [content, this]);
        else if (where === 'afterend')
          apply(insertBefore, parent, [content, apply(nextSiblingOf, this, [])]);
        else if (where === 'afterbegin')
          apply(insertBefore, this, [content, apply(firstChildOf, this, [])]);
        else apply(appendChild, this, [content]);
      },
  );
  replace(
    Range.prototype,
    'createContextualFragment',
    () =>
      function createContextualFragment(value) {
        return parseInert(toText(value), null);
      },
  );
  replace(
    window.DOMParser?.prototype,
    'parseFromString',
    (original) =>
      function parseFromString(...args) {
        const parsed = apply(original, this, args);
        purge(parsed);
        return parsed;
      },
  );
  replace(
    Document,
    'parseHTMLUnsafe',
    (original) =>
      function parseHTMLUnsafe(...args) {
        const parsed = apply(original, this, args);
        purge(parsed);
        return parsed;
      },
  );

  // Nor put into anything: a frame is refused, frames inside what is put are removed first.
  const checked = (indexes) => (original) =>
    function (...args) {
      for (let index = 0; index < args.length; index += 1) {
        if (indexes !== null && indexes[index] !== true) continue;
        if (isFrame(args[index])) refuse(`<${nameOf(args[index])}>`);
        purge(args[index]);
      }
      return apply(original, this, args);
    };
  const FIRST = [true];
  const SECOND = [false, true];
  replace(Node.prototype, 'appendChild', checked(FIRST));
  replace(Node.prototype, 'insertBefore', checked(FIRST));
  replace(Node.prototype, 'replaceChild', checked(FIRST));
  for (const owner of [Element.prototype, Document.prototype, DocumentFragment.prototype]) {
    for (const name of ['append', 'prepend', 'replaceChildren'])
      replace(owner, name, checked(null));
  }
  for (const owner of [Element.prototype, CharacterData.prototype, DocumentType.prototype]) {
    for (const name of ['before', 'after', 'replaceWith']) replace(owner, name, checked(null));
  }
  replace(Element.prototype, 'insertAdjacentElement', checked(SECOND));
  replace(Element.prototype, 'moveBefore', checked(FIRST));
  replace(Range.prototype, 'insertNode', checked(FIRST));
  replace(Range.prototype, 'surroundContents', checked(FIRST));

  // A frame that exists anyway leads nowhere.
  for (const frameClass of [
    window.HTMLIFrameElement,
    window.HTMLFrameElement,
    window.HTMLObjectElement,
    window.HTMLEmbedElement,
  ]) {
    if (!frameClass) continue;
    for (const name of ['contentWindow', 'contentDocument']) {
      const found = describe(frameClass.prototype, name);
      if (found?.get) defineProperty(frameClass.prototype, name, { ...found, get: () => null });
    }
    replace(frameClass.prototype, 'getSVGDocument', () => () => null);
  }

  // The page's own markup: its frames go before any of its scripts runs, as the parser runs
  // pending observers before each script and each custom element it makes, and before any
  // event they raise reaches the page.
  const observer = new MutationObserver((records) => {
    for (let record = 0; record < records.length; record += 1) {
      const nodes = apply(recordNodes, records[record], []);
      for (let index = apply(listLength, nodes, []) - 1; index >= 0; index -= 1) {
        purge(apply(listItem, nodes, [index]));
      }
    }
  });
  observer.observe(page, { childList: true, subtree: true });
  const stopFrames = (event) => {
    if (purge(apply(eventTarget, event, [])) > 0) apply(stopEvent, event, []);
  };
  for (const type of ['DOMNodeInserted', 'DOMNodeInsertedIntoDocument', 'DOMSubtreeModified']) {
    window.addEventListener(type, stopFrames, true);
  }
  // A load never reaches the window: a frame's is caught at the document, first of all.
  page.addEventListener('load', stopFrames, true);
})();
