//! Whether an SVG icon only draws: a strict subset of XML whose elements and attributes come from
//! an allowlist, whose references only point to an `#id` in the same file, and which holds nothing
//! a parser could read another way. Nothing is cleaned: a file passes as it is or is refused.

use crate::text::is_description_character;

/// The largest icon taken, in bytes.
pub const MAX_BYTES: usize = 256 * 1024;

/// The most elements that may be open at once, the root included.
pub const MAX_DEPTH: usize = 64;

/// The elements an icon may use.
pub const ELEMENTS: [&str; 30] = [
    "svg",
    "g",
    "defs",
    "title",
    "desc",
    "symbol",
    "use",
    "path",
    "rect",
    "circle",
    "ellipse",
    "line",
    "polyline",
    "polygon",
    "linearGradient",
    "radialGradient",
    "stop",
    "clipPath",
    "mask",
    "filter",
    "feBlend",
    "feColorMatrix",
    "feComposite",
    "feDropShadow",
    "feFlood",
    "feGaussianBlur",
    "feMerge",
    "feMergeNode",
    "feMorphology",
    "feOffset",
];

/// The attributes an icon may give a plain value, besides `xmlns`, `xmlns:xlink`, `href`,
/// `xlink:href` and `id`, which have rules of their own.
pub const ATTRIBUTES: [&str; 77] = [
    "version",
    "width",
    "height",
    "x",
    "y",
    "viewBox",
    "preserveAspectRatio",
    "transform",
    "d",
    "points",
    "cx",
    "cy",
    "r",
    "rx",
    "ry",
    "x1",
    "y1",
    "x2",
    "y2",
    "fx",
    "fy",
    "fr",
    "pathLength",
    "offset",
    "fill",
    "fill-opacity",
    "fill-rule",
    "stroke",
    "stroke-width",
    "stroke-opacity",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-miterlimit",
    "stroke-dasharray",
    "stroke-dashoffset",
    "opacity",
    "color",
    "display",
    "visibility",
    "shape-rendering",
    "vector-effect",
    "paint-order",
    "gradientUnits",
    "gradientTransform",
    "spreadMethod",
    "stop-color",
    "stop-opacity",
    "clip-path",
    "clip-rule",
    "clipPathUnits",
    "mask",
    "mask-type",
    "maskUnits",
    "maskContentUnits",
    "filter",
    "filterUnits",
    "primitiveUnits",
    "color-interpolation",
    "color-interpolation-filters",
    "in",
    "in2",
    "result",
    "stdDeviation",
    "dx",
    "dy",
    "mode",
    "operator",
    "k1",
    "k2",
    "k3",
    "k4",
    "radius",
    "type",
    "values",
    "flood-color",
    "flood-opacity",
    "edgeMode",
];

const SVG_NAMESPACE: &str = "http://www.w3.org/2000/svg";
const XLINK_NAMESPACE: &str = "http://www.w3.org/1999/xlink";

/// The functions a plain value may call, in lowercase.
const FUNCTIONS: [&str; 11] = [
    "url",
    "rgb",
    "rgba",
    "hsl",
    "hsla",
    "matrix",
    "translate",
    "scale",
    "rotate",
    "skewx",
    "skewy",
];

/// Why an icon is refused, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SvgError {
    /// The rule the icon breaks.
    pub rule: Rule,
    /// 1-based line of the place where the problem was found.
    pub line: usize,
    /// The element or attribute the problem is about, when there is one.
    pub name: Option<String>,
}

impl SvgError {
    fn new(rule: Rule, line: usize, name: Option<&str>) -> Self {
        Self {
            rule,
            line,
            name: name.map(str::to_owned),
        }
    }
}

/// The rules an icon can break.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    /// The file is larger than [`MAX_BYTES`].
    TooLarge,
    /// More than [`MAX_DEPTH`] elements are open at once.
    TooDeep,
    /// The file is not UTF-8.
    NotUtf8,
    /// The XML is broken, or takes a form the subset leaves out.
    Malformed,
    /// A document type, CDATA section or processing instruction, or an XML declaration other than
    /// version 1.0 in UTF-8.
    Declaration,
    /// An entity or character reference.
    Reference,
    /// The root is not `svg` in the SVG namespace, or `xmlns` is somewhere else.
    Root,
    /// An element outside [`ELEMENTS`], or any element inside `title` or `desc`.
    Element,
    /// An attribute outside [`ATTRIBUTES`], or one with rules of its own where they refuse it.
    Attribute,
    /// An attribute value that is not plain, or a reference that does not point to an `#id`.
    Value,
    /// Text outside `title` and `desc`, or a character their text may not hold.
    Text,
}

/// Checks that an icon only draws. The first problem in document order is the error.
pub fn check(bytes: &[u8]) -> Result<(), SvgError> {
    if bytes.len() > MAX_BYTES {
        return Err(SvgError::new(Rule::TooLarge, 1, None));
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        return Err(SvgError::new(Rule::NotUtf8, 1, None));
    };
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let mut checker = Checker {
        cursor: Cursor { text, position: 0 },
        open: Vec::new(),
        xlink: false,
    };
    checker.document()
}

/// Reads a whole icon, keeping the elements that are open.
struct Checker<'a> {
    cursor: Cursor<'a>,
    /// The open elements, the root first.
    open: Vec<&'a str>,
    /// Whether the root declared the xlink namespace, which lets `xlink:href` in.
    xlink: bool,
}

impl<'a> Checker<'a> {
    fn document(&mut self) -> Result<(), SvgError> {
        if self.cursor.at_declaration() {
            self.declaration()?;
        }
        self.misc()?;
        self.elements()?;
        self.misc()?;
        if !self.cursor.at_end() {
            return Err(self.cursor.error(Rule::Malformed));
        }
        Ok(())
    }

    /// The XML declaration, the cursor on its `<?xml`.
    fn declaration(&mut self) -> Result<(), SvgError> {
        let text = self.cursor.text;
        let start = self.cursor.position + "<?xml".len();
        let Some(length) = text[start..].find("?>") else {
            return Err(self.cursor.error(Rule::Malformed));
        };
        let end = start + length;
        let mut inner = Cursor {
            text: &text[..end],
            position: start,
        };
        // Version, encoding and standalone come in this order, each at most once.
        let mut last = 0;
        loop {
            let spaced = inner.skip_whitespace();
            if last > 0 && inner.at_end() {
                break;
            }
            if !spaced {
                return Err(inner.error(Rule::Malformed));
            }
            let attribute = inner.attribute()?;
            let next = match (attribute.name, attribute.value) {
                ("version", "1.0") => 1,
                ("encoding", value) if value.eq_ignore_ascii_case("utf-8") => 2,
                ("standalone", "yes" | "no") => 3,
                _ => 0,
            };
            let in_order = if last == 0 { next == 1 } else { next > last };
            if !in_order {
                return Err(inner.error_at(attribute.at, Rule::Declaration, None));
            }
            last = next;
        }
        self.cursor.position = end + "?>".len();
        Ok(())
    }

    /// Whitespace and comments before or after the root.
    fn misc(&mut self) -> Result<(), SvgError> {
        self.cursor.skip_whitespace();
        while self.cursor.at_markup() {
            self.comment()?;
            self.cursor.skip_whitespace();
        }
        Ok(())
    }

    /// A comment, the cursor on `<!` or `<?`, where nothing else may start. It holds no `--`, does
    /// not end with `-`, and has only description characters other than `<`, `>` and `&`.
    fn comment(&mut self) -> Result<(), SvgError> {
        if !self.cursor.eat("<!--") {
            return Err(self.cursor.error(Rule::Declaration));
        }
        let start = self.cursor.position;
        let rest = self.cursor.rest();
        let Some(length) = rest.find("-->") else {
            return Err(self.cursor.error(Rule::Malformed));
        };
        let content = &rest[..length];
        for (offset, character) in content.char_indices() {
            let refused = match character {
                '<' | '>' | '&' => true,
                '-' => matches!(content[offset + 1..].chars().next(), None | Some('-')),
                _ => !is_description_character(character),
            };
            if refused {
                let at = start + offset;
                return Err(self.cursor.error_at(at, Rule::Malformed, None));
            }
        }
        self.cursor.position += length + "-->".len();
        Ok(())
    }

    /// The root element and all it holds. Whitespace and comments before it are read already, so
    /// what comes first here is its start tag or a mistake.
    fn elements(&mut self) -> Result<(), SvgError> {
        loop {
            if self.cursor.at_end() {
                return Err(self.cursor.error(Rule::Malformed));
            }
            if self.cursor.looking_at("</") {
                self.end_tag()?;
            } else if self.cursor.at_markup() {
                self.comment()?;
            } else if self.cursor.looking_at("<") {
                self.start_tag()?;
            } else {
                self.text()?;
            }
            if self.open.is_empty() {
                return Ok(());
            }
        }
    }

    /// A start tag, the cursor on its `<`.
    fn start_tag(&mut self) -> Result<(), SvgError> {
        self.cursor.position += "<".len();
        let at = self.cursor.position;
        let name = self.cursor.name()?;
        let root = self.open.is_empty();
        if root && name != "svg" {
            return Err(self.cursor.error_at(at, Rule::Root, Some(name)));
        }
        let parent = self.open.last().copied();
        if matches!(parent, Some("title" | "desc")) || !ELEMENTS.contains(&name) {
            return Err(self.cursor.error_at(at, Rule::Element, Some(name)));
        }
        let closed = self.attributes(root)?;
        if !closed {
            self.open.push(name);
            if self.open.len() > MAX_DEPTH {
                return Err(self.cursor.error(Rule::TooDeep));
            }
        }
        Ok(())
    }

    /// The attributes of a start tag up to its end. Says whether the tag closed itself.
    fn attributes(&mut self, root: bool) -> Result<bool, SvgError> {
        let mut names = Vec::new();
        let mut namespace = false;
        let closed = loop {
            let spaced = self.cursor.skip_whitespace();
            if self.cursor.eat("/>") {
                break true;
            }
            if self.cursor.eat(">") {
                break false;
            }
            if !spaced {
                return Err(self.cursor.error(Rule::Malformed));
            }
            let attribute = self.cursor.attribute()?;
            if names.contains(&attribute.name) {
                return Err(self.cursor.error_at(attribute.at, Rule::Malformed, None));
            }
            names.push(attribute.name);
            self.check_attribute(attribute, root)?;
            // An `xmlns` gets through the check only as the SVG namespace on the root.
            namespace |= attribute.name == "xmlns";
        };
        if root && !namespace {
            return Err(self.cursor.error(Rule::Root));
        }
        Ok(closed)
    }

    /// One attribute of a start tag, by the first of the rules for it that applies.
    fn check_attribute(&mut self, attribute: Attribute<'a>, root: bool) -> Result<(), SvgError> {
        let Attribute { name, value, .. } = attribute;
        let refuse = |rule: Rule, at: usize| self.cursor.error_at(at, rule, Some(name));
        let fault = match name {
            "xmlns" if root && value == SVG_NAMESPACE => None,
            "xmlns" => return Err(refuse(Rule::Root, attribute.at)),
            "xmlns:xlink" if root && value == XLINK_NAMESPACE => {
                self.xlink = true;
                None
            }
            "href" if !root => fault_unless(is_local_reference(value)),
            "xlink:href" if !root && self.xlink => fault_unless(is_local_reference(value)),
            "id" => fault_unless(is_id(value)),
            _ if ATTRIBUTES.contains(&name) => plain_value_fault(value),
            _ => return Err(refuse(Rule::Attribute, attribute.at)),
        };
        match fault {
            Some(offset) => Err(refuse(Rule::Value, attribute.value_at + offset)),
            None => Ok(()),
        }
    }

    /// An end tag, the cursor on its `</`.
    fn end_tag(&mut self) -> Result<(), SvgError> {
        self.cursor.position += "</".len();
        let at = self.cursor.position;
        let name = self.cursor.name()?;
        if self.open.pop() != Some(name) {
            return Err(self.cursor.error_at(at, Rule::Malformed, None));
        }
        self.cursor.skip_whitespace();
        if !self.cursor.eat(">") {
            return Err(self.cursor.error(Rule::Malformed));
        }
        Ok(())
    }

    /// Text up to the next `<`.
    fn text(&mut self) -> Result<(), SvgError> {
        let Some(&parent) = self.open.last() else {
            return Err(self.cursor.error(Rule::Malformed));
        };
        let start = self.cursor.position;
        let text = self.cursor.run(|character| character != '<');
        let described = matches!(parent, "title" | "desc");
        for (offset, character) in text.char_indices() {
            let at = start + offset;
            if character == '&' {
                return Err(self.cursor.error_at(at, Rule::Reference, None));
            }
            let allowed = if described {
                character != '>' && is_description_character(character)
            } else {
                is_whitespace(character)
            };
            if !allowed {
                return Err(self.cursor.error_at(at, Rule::Text, Some(parent)));
            }
        }
        self.cursor.position += text.len();
        Ok(())
    }
}

/// A byte offset into the text, and the reading done from there.
struct Cursor<'a> {
    text: &'a str,
    position: usize,
}

impl<'a> Cursor<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.position..]
    }

    fn at_end(&self) -> bool {
        self.position == self.text.len()
    }

    fn looking_at(&self, prefix: &str) -> bool {
        self.rest().starts_with(prefix)
    }

    /// At `<!` or `<?`, where a comment is the only thing that may start.
    fn at_markup(&self) -> bool {
        self.looking_at("<!") || self.looking_at("<?")
    }

    /// At `<?xml` followed by whitespace, which starts an XML declaration.
    fn at_declaration(&self) -> bool {
        let after = self.rest().strip_prefix("<?xml").unwrap_or_default();
        after.starts_with(is_whitespace)
    }

    /// Steps over `prefix` when the text goes on with it.
    fn eat(&mut self, prefix: &str) -> bool {
        let found = self.looking_at(prefix);
        if found {
            self.position += prefix.len();
        }
        found
    }

    /// The longest run of characters from here that `allowed` takes.
    fn run(&self, allowed: impl Fn(char) -> bool) -> &'a str {
        let rest = self.rest();
        &rest[..rest.len() - rest.trim_start_matches(allowed).len()]
    }

    /// Steps over whitespace and says whether there was any.
    fn skip_whitespace(&mut self) -> bool {
        let length = self.run(is_whitespace).len();
        self.position += length;
        length > 0
    }

    /// A name: ASCII letters, digits and `:-_.`, starting with a letter or `_`.
    fn name(&mut self) -> Result<&'a str, SvgError> {
        let name = self.run(is_name_character);
        if !name.starts_with(is_name_start) {
            return Err(self.error(Rule::Malformed));
        }
        self.position += name.len();
        Ok(name)
    }

    /// `name="value"` or `name='value'`, whose value holds neither `<` nor a reference.
    fn attribute(&mut self) -> Result<Attribute<'a>, SvgError> {
        let at = self.position;
        let name = self.name()?;
        self.skip_whitespace();
        if !self.eat("=") {
            return Err(self.error(Rule::Malformed));
        }
        self.skip_whitespace();
        let quote = match self.rest().chars().next() {
            Some(quote @ ('"' | '\'')) => quote,
            _ => return Err(self.error(Rule::Malformed)),
        };
        let value_at = self.position + 1;
        let Some(length) = self.text[value_at..].find(quote) else {
            return Err(self.error(Rule::Malformed));
        };
        let value = &self.text[value_at..value_at + length];
        if let Some(offset) = value.find(['<', '&']) {
            let rule = if value[offset..].starts_with('<') {
                Rule::Malformed
            } else {
                Rule::Reference
            };
            return Err(self.error_at(value_at + offset, rule, None));
        }
        self.position = value_at + length + 1;
        Ok(Attribute {
            name,
            value,
            at,
            value_at,
        })
    }

    /// A problem here that is about no element or attribute in particular.
    fn error(&self, rule: Rule) -> SvgError {
        self.error_at(self.position, rule, None)
    }

    fn error_at(&self, at: usize, rule: Rule, name: Option<&str>) -> SvgError {
        let breaks = self.text.bytes().take(at).filter(|&byte| byte == b'\n');
        SvgError::new(rule, 1 + breaks.count(), name)
    }
}

/// One `name="value"` of a start tag or of the XML declaration.
#[derive(Clone, Copy)]
struct Attribute<'a> {
    name: &'a str,
    value: &'a str,
    /// Where the name starts.
    at: usize,
    /// Where the value starts, after its quote.
    value_at: usize,
}

/// Whitespace as XML has it: space, tab, line feed and carriage return.
fn is_whitespace(character: char) -> bool {
    matches!(character, ' ' | '\t' | '\n' | '\r')
}

fn is_name_start(character: char) -> bool {
    character.is_ascii_alphabetic() || character == '_'
}

fn is_name_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, ':' | '-' | '_' | '.')
}

fn is_id_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.')
}

fn is_function_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '-' | '_')
}

fn is_plain_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b" \t\n\r#.,+-_%()".contains(&byte)
}

/// An id: ASCII letters, digits and `_-.`, starting with a letter or `_`.
fn is_id(value: &str) -> bool {
    value.starts_with(is_name_start) && value.chars().all(is_id_character)
}

/// `#` and an id: a reference to an element of the same file.
fn is_local_reference(value: &str) -> bool {
    value.strip_prefix('#').is_some_and(is_id)
}

/// A value that is wrong as a whole is wrong from its start.
fn fault_unless(valid: bool) -> Option<usize> {
    (!valid).then_some(0)
}

/// Where `value` stops being plain, as an offset into it. A plain value holds ASCII letters,
/// digits, whitespace and `#.,+-_%()`, and calls only `FUNCTIONS`, `url` on a local reference.
fn plain_value_fault(value: &str) -> Option<usize> {
    if let Some(offset) = value.bytes().position(|byte| !is_plain_byte(byte)) {
        return Some(offset);
    }
    let mut from = 0;
    while let Some(found) = value[from..].find('(') {
        let open = from + found;
        let before = &value[..open];
        let start = before.trim_end_matches(is_function_character).len();
        let function = before[start..].to_ascii_lowercase();
        if !FUNCTIONS.contains(&function.as_str()) {
            return Some(start);
        }
        from = open + 1;
        if function == "url" {
            let inside = &value[from..];
            match inside.find(')') {
                Some(length) if is_local_reference(&inside[..length]) => from += length + 1,
                _ => return Some(start),
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPEN: &str = r#"<svg xmlns="http://www.w3.org/2000/svg">"#;
    const EMPTY: &str = r#"<svg xmlns="http://www.w3.org/2000/svg"/>"#;

    /// An icon whose root holds `body`.
    fn icon(body: &str) -> String {
        format!("{OPEN}{body}</svg>")
    }

    /// An empty icon whose root also has the attributes in `extra`.
    fn root_with(extra: &str) -> String {
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" {extra}/>"#)
    }

    #[track_caller]
    fn passes(svg: &str) {
        assert_eq!(check(svg.as_bytes()), Ok(()), "{svg}");
    }

    #[track_caller]
    fn refused(svg: &str) -> SvgError {
        check(svg.as_bytes()).expect_err(svg)
    }

    #[track_caller]
    fn refuses(svg: &str, rule: Rule, name: Option<&str>) {
        let error = refused(svg);
        assert_eq!((error.rule, error.name.as_deref()), (rule, name), "{svg}");
    }

    #[test]
    fn the_example_icons_pass() {
        let quota = include_bytes!("../../../sdk/examples/quota-alerts/assets/icon.svg");
        let activity = include_bytes!("../../../sdk/examples/account-activity/assets/icon.svg");
        assert_eq!(check(quota), Ok(()));
        assert_eq!(check(activity), Ok(()));
    }

    #[test]
    fn a_minified_icon_with_local_references_passes() {
        passes(concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24""#,
            r#" xmlns:xlink="http://www.w3.org/1999/xlink"><defs>"#,
            r#"<linearGradient id="g" x2="1" gradientTransform="rotate(90 .5 .5)">"#,
            r##"<stop offset="0" stop-color="#fff"/>"##,
            r#"<stop offset="1" stop-color="rgb(10, 20, 30)" stop-opacity=".5"/>"#,
            r##"</linearGradient><radialGradient id="r" href="#g"/>"##,
            r#"<path id="a" d="M2 2h20v20H2z"/></defs>"#,
            r##"<use href="#a" fill="url(#g)"/>"##,
            r##"<use xlink:href="#a" transform="translate(2 3) rotate(45 12 12)"/>"##,
            "</svg>",
        ));
    }

    #[test]
    fn a_byte_order_mark_plain_declarations_and_comments_pass() {
        passes(&format!("\u{FEFF}{EMPTY}"));
        for declaration in [
            r#"<?xml version="1.0"?>"#,
            r#"<?xml version="1.0" encoding="UTF-8"?>"#,
            r#"<?xml version="1.0" encoding="utf-8" standalone="no"?>"#,
            r#"<?xml version='1.0' standalone='yes' ?>"#,
            "<?xml\tversion = \"1.0\"\r\n?>",
        ] {
            passes(&format!("\u{FEFF}{declaration}\r\n{EMPTY}"));
        }
        let inside = icon("<!-- a comment - with a dash --><g/><!---->");
        passes(&format!("<!-- before -->\n{inside}\n<!-- after -->\n"));
    }

    #[test]
    fn titles_quotes_and_spacing_pass() {
        passes(EMPTY);
        let titled = icon("<title>Alerts 配额 😀</title><desc>A\nB\tC</desc>");
        passes(&titled);
        let quoted = "<svg xmlns='http://www.w3.org/2000/svg'><path d='M0 0h16'/></svg>";
        passes(quoted);
        passes(&icon("<g\n fill = \"red\"\n stroke-width='2'\n></g >"));
        passes(&icon(r#"<rect fill="URL(#a)" transform="skewX(10)"/>"#));
    }

    #[test]
    fn the_size_is_limited() {
        let mut svg = EMPTY.to_owned();
        svg.push_str(&" ".repeat(MAX_BYTES - svg.len()));
        passes(&svg);
        svg.push(' ');
        assert_eq!(refused(&svg), SvgError::new(Rule::TooLarge, 1, None));
    }

    #[test]
    fn the_depth_is_limited() {
        let nested = |depth: usize| icon(&("<g>".repeat(depth) + &"</g>".repeat(depth)));
        passes(&nested(MAX_DEPTH - 1));
        refuses(&nested(MAX_DEPTH), Rule::TooDeep, None);
        refuses(&nested(MAX_DEPTH + 1), Rule::TooDeep, None);
    }

    #[test]
    fn bytes_that_are_not_utf8_are_refused() {
        let bytes = [OPEN.as_bytes(), b"\xFF</svg>"].concat();
        assert_eq!(check(&bytes), Err(SvgError::new(Rule::NotUtf8, 1, None)));
    }

    #[test]
    fn elements_outside_the_list_are_refused() {
        for element in [
            "script",
            "style",
            "foreignObject",
            "image",
            "a",
            "text",
            "animate",
        ] {
            let svg = icon(&format!("<{element}>x</{element}>"));
            refuses(&svg, Rule::Element, Some(element));
        }
    }

    #[test]
    fn attributes_outside_the_list_are_refused() {
        for (svg, attribute) in [
            (icon(r#"<rect style="fill:red"/>"#), "style"),
            (icon(r#"<rect class="a"/>"#), "class"),
            (icon(r#"<g xml:space="preserve"/>"#), "xml:space"),
            (root_with(r#"onload="alert(1)""#), "onload"),
            (root_with(r##"href="#a""##), "href"),
            (root_with(r#"xmlns:xlink="x""#), "xmlns:xlink"),
            (icon(r##"<use xlink:href="#a"/>"##), "xlink:href"),
        ] {
            refuses(&svg, Rule::Attribute, Some(attribute));
        }
    }

    #[test]
    fn values_stay_plain_and_references_stay_in_the_file() {
        for (body, attribute) in [
            (r#"<use href="https://example.com/a.svg#b"/>"#, "href"),
            (r#"<use href="data:image/svg+xml;base64,AA"/>"#, "href"),
            (r##"<use href="#"/>"##, "href"),
            (r#"<rect fill="url(javascript:x)"/>"#, "fill"),
            (r#"<rect fill="url( #a )"/>"#, "fill"),
            (r#"<rect fill="url(#a"/>"#, "fill"),
            (r#"<rect fill="expression(x)"/>"#, "fill"),
            (r#"<rect fill="(1)"/>"#, "fill"),
            (r#"<rect fill="red;"/>"#, "fill"),
            (r#"<g id="1a"/>"#, "id"),
        ] {
            refuses(&icon(body), Rule::Value, Some(attribute));
        }
    }

    #[test]
    fn declarations_other_than_plain_xml_are_refused() {
        for declaration in [
            "<!DOCTYPE svg>",
            r#"<!DOCTYPE svg [<!ENTITY a "b">]>"#,
            r#"<?xml version="1.1"?>"#,
            r#"<?xml encoding="UTF-8" version="1.0"?>"#,
            r#"<?xml version="1.0" foo="bar"?>"#,
            r#"<?xml version="1.0" version="1.0"?>"#,
            r#"<?xml version="1.0" standalone="no" encoding="UTF-8"?>"#,
            r#"<?xml version="1.0" encoding="latin1"?>"#,
            r#"<?xml-stylesheet href="a.css"?>"#,
            r#" <?xml version="1.0"?>"#,
            "<!-- first --><?xml version=\"1.0\"?>",
        ] {
            refuses(&format!("{declaration}{EMPTY}"), Rule::Declaration, None);
        }
        refuses(&icon("<![CDATA[x]]>"), Rule::Declaration, None);
        refuses(&icon("<?php x ?>"), Rule::Declaration, None);
        refuses(&format!("{EMPTY}<?php x ?>"), Rule::Declaration, None);
    }

    #[test]
    fn references_are_refused() {
        for svg in [
            icon("<title>a &amp; b</title>"),
            icon("<g>&#32;</g>"),
            icon(r#"<rect fill="&#35;fff"/>"#),
            format!("<?xml version=\"&#49;.0\"?>{EMPTY}"),
        ] {
            refuses(&svg, Rule::Reference, None);
        }
    }

    #[test]
    fn the_root_is_svg_in_the_svg_namespace() {
        for (svg, name) in [
            (r#"<svg xmlns="svg"/>"#, Some("xmlns")),
            (r#"<svg xmlns=""/>"#, Some("xmlns")),
            ("<svg/>", None),
            (r#"<svg width="1"></svg>"#, None),
            ("<html/>", Some("html")),
        ] {
            refuses(svg, Rule::Root, name);
        }
        let inner = icon(r#"<g xmlns="http://www.w3.org/2000/svg"/>"#);
        refuses(&inner, Rule::Root, Some("xmlns"));
    }

    #[test]
    fn text_goes_only_in_titles_and_descriptions() {
        for (body, rule, name) in [
            ("<title><g/></title>", Rule::Element, "g"),
            ("<desc><title/></desc>", Rule::Element, "title"),
            ("<g>hello</g>", Rule::Text, "g"),
            ("hello", Rule::Text, "svg"),
            ("<g>\u{A0}</g>", Rule::Text, "g"),
            ("<title>a > b</title>", Rule::Text, "title"),
            ("<desc>a\u{202E}b</desc>", Rule::Text, "desc"),
        ] {
            refuses(&icon(body), rule, Some(name));
        }
    }

    #[test]
    fn broken_xml_is_malformed() {
        for svg in [
            String::new(),
            format!("x{EMPTY}"),
            format!("{EMPTY}x"),
            format!("{EMPTY}{EMPTY}"),
            format!("{OPEN}<g></g>"),
            format!("<?xml ?>{EMPTY}"),
            format!("<?xml version=\"1.0\"{EMPTY}"),
            format!("<?xml version=\"1.0\"encoding=\"UTF-8\"?>{EMPTY}"),
            icon("<!-- a -- b -->"),
            icon("<!-- a --->"),
            icon("<!-- a > b -->"),
            icon("<!-- a"),
            icon("<g></defs>"),
            icon("</g>"),
            icon(r#"<rect x="1" x="2"/>"#),
            icon(r#"<rect x="1"y="2"/>"#),
            icon("<rect x=1/>"),
            icon("<rect x/>"),
            icon(r#"<rect fill="a<b"/>"#),
            icon("<1/>"),
            icon("<g/ >"),
        ] {
            refuses(&svg, Rule::Malformed, None);
        }
    }

    #[test]
    fn the_first_problem_in_document_order_is_the_error() {
        for (body, rule) in [
            (r#"<rect fill="a&b<c"/>"#, Rule::Reference),
            (r#"<rect fill="a<b&c"/>"#, Rule::Malformed),
            (r#"<rect onclick="&"/>"#, Rule::Reference),
            (r#"<foo onclick="x"/>"#, Rule::Element),
            ("<g>x&amp;</g>", Rule::Text),
            ("<g>&amp;x</g>", Rule::Reference),
        ] {
            assert_eq!(refused(&icon(body)).rule, rule, "{body}");
        }
    }

    #[test]
    fn a_problem_is_reported_on_its_line() {
        let svg = format!("{OPEN}\n  <g>\n    <script/>\n  </g>\n</svg>\n");
        let expected = SvgError::new(Rule::Element, 3, Some("script"));
        assert_eq!(refused(&svg), expected);
        let svg = format!("{OPEN}\n<path\nd=\"M0 0\"\nfill=\"red;\"/>\n</svg>");
        let expected = SvgError::new(Rule::Value, 4, Some("fill"));
        assert_eq!(refused(&svg), expected);
    }
}
