//! `Sanitize()`: untrusted HTML made safe to put in a page, by an allowlist of tags, attributes, URL schemes and CSS
//! properties. A port of SanitizerWriter / SanitizerPolicy of z3l.FastHtmlParser.
//!
//! Nothing of the input is copied as it is: a kept tag is written by its lower-case name with its kept attributes in
//! double quotes (their values decoded, checked and escaped), every text is decoded and escaped, comments and what is
//! left of markup in the text (end tags, a tag cut off) are dropped, and every element that is opened is closed where
//! the parser ended it. A browser therefore reads the result as it was written, whatever the parser made of the
//! input: the result has only allowed tags, and no text in it can start markup.

use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::LazyLock;

use crate::decode::{decode, match_named, match_numeric, needs_decoding};
use crate::links::resolve;
use crate::markdown::in_table;
use crate::markdown_chars::LETTER;
use crate::names::{TAG_COUNT, TAG_NAMES};
use crate::parse::{implied_ends, is_markup_start, lookup_tag, Rule, TABLES};
use crate::{Document, Node, NodeData, Tag, NO_CUSTOM};

/// What [`Document::sanitize_with`] keeps of untrusted HTML: the tags, attributes, URL schemes and CSS properties
/// that are allowed. Every set starts with the defaults and can be changed in place; names are matched without
/// regard to case.
///
/// Whatever is in the sets, these are never written: attributes whose name starts with `on` (event handlers),
/// `srcdoc`, and the tags `script`, `style`, `template`, `noscript`, `noembed`, `noframes`, `xmp`, `plaintext`,
/// `listing`, `base`, `meta`, `link`, `frame`, `frameset`, `svg` and `math`: in a browser their content is not read
/// as HTML, or they change how the rest of the page is read, so escaping their content does not make it safe.
///
/// ```
/// use fasthtmlparser::{sanitize_html_with, SanitizeOptions};
///
/// let mut options = SanitizeOptions {
///     link_rel: Some("nofollow noopener".into()),
///     ..SanitizeOptions::default()
/// };
/// options.allowed_tags.insert("iframe".into()); // video embeds
/// options.removed_with_content.remove("iframe");
/// options.allowed_attributes.remove("style");
///
/// assert_eq!(
///     sanitize_html_with(r#"<a href="/x" style="color:red" onclick="x()">link</a>"#, &options),
///     r#"<a href="/x" rel="nofollow noopener">link</a>"#
/// );
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SanitizeOptions {
    /// Tags that are kept. A tag that is not in the set is left out, its content stays (unless the tag is in
    /// [`removed_with_content`](Self::removed_with_content)). Default: [`SanitizeOptions::DEFAULT_TAGS`], the tags of
    /// text, lists, tables, links, images and the page sections; no forms, frames or media.
    pub allowed_tags: HashSet<String>,
    /// Attributes that are kept on every allowed tag. Default: [`SanitizeOptions::DEFAULT_ATTRIBUTES`]: `href`,
    /// `src`, `alt`, `title`, `class`, `id`, `style`, the table and list attributes, the old presentation attributes.
    pub allowed_attributes: HashSet<String>,
    /// Attributes that hold a URL: a value whose scheme is not in [`allowed_schemes`](Self::allowed_schemes) is left
    /// out with its attribute (`javascript:`, `data:`, `vbscript:`). `srcset` is checked URL by URL.
    /// Default: [`SanitizeOptions::DEFAULT_URL_ATTRIBUTES`].
    pub url_attributes: HashSet<String>,
    /// URL schemes that are kept. Default: `http`, `https`, `mailto`, `tel`. A relative URL has none and is kept.
    pub allowed_schemes: HashSet<String>,
    /// CSS properties kept in a `style` attribute (when `style` is allowed): colors, fonts, text alignment, margins,
    /// padding, borders, sizes. A value with `url(`, `expression`, a backslash, a comment or `<` is left out with its
    /// property. Default: [`SanitizeOptions::DEFAULT_CSS_PROPERTIES`].
    pub allowed_css_properties: HashSet<String>,
    /// Tags that are left out together with their content: script, style, form controls with their options, frames,
    /// objects, media players with their fallback text, `title`, `svg`, `math`. Removing a tag from this set keeps
    /// its content as text; an allowed tag is kept whether it is here or not.
    /// Default: [`SanitizeOptions::DEFAULT_REMOVED_WITH_CONTENT`].
    pub removed_with_content: HashSet<String>,
    /// Keeps `data-*` attributes. Default: false.
    pub allow_data_attributes: bool,
    /// Keeps images inlined in the page: a `data:image/...` URL (png, gif, jpeg, webp, avif, bmp, ico; not svg) in
    /// `src` of `img`. Default: false.
    pub allow_data_images: bool,
    /// Relative URLs are made absolute when the document has a page URL ([`Document::parse_with_url`]).
    /// Default: true.
    pub absolute_urls: bool,
    /// When set, every kept link (`a` with `href`) gets this `rel`, in place of its own: `"nofollow noopener"` for
    /// links in comments. Default: None (the link's own `rel`, if allowed).
    pub link_rel: Option<String>,
}

fn set(names: &[&str]) -> HashSet<String> {
    names.iter().map(|s| s.to_string()).collect()
}

impl Default for SanitizeOptions {
    fn default() -> Self {
        SanitizeOptions {
            allowed_tags: set(Self::DEFAULT_TAGS),
            allowed_attributes: set(Self::DEFAULT_ATTRIBUTES),
            url_attributes: set(Self::DEFAULT_URL_ATTRIBUTES),
            allowed_schemes: set(Self::DEFAULT_SCHEMES),
            allowed_css_properties: set(Self::DEFAULT_CSS_PROPERTIES),
            removed_with_content: set(Self::DEFAULT_REMOVED_WITH_CONTENT),
            allow_data_attributes: false,
            allow_data_images: false,
            absolute_urls: true,
            link_rel: None,
        }
    }
}

impl SanitizeOptions {
    /// The default tags of [`allowed_tags`](Self::allowed_tags).
    pub const DEFAULT_TAGS: &'static [&'static str] = &[
        "a",
        "abbr",
        "acronym",
        "address",
        "area",
        "article",
        "aside",
        "b",
        "bdi",
        "bdo",
        "big",
        "blockquote",
        "br",
        "caption",
        "center",
        "cite",
        "code",
        "col",
        "colgroup",
        "data",
        "dd",
        "del",
        "details",
        "dfn",
        "dir",
        "div",
        "dl",
        "dt",
        "em",
        "figcaption",
        "figure",
        "font",
        "footer",
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "header",
        "hgroup",
        "hr",
        "i",
        "img",
        "ins",
        "kbd",
        "li",
        "main",
        "map",
        "mark",
        "menu",
        "nav",
        "ol",
        "p",
        "picture",
        "pre",
        "q",
        "rp",
        "rt",
        "ruby",
        "s",
        "samp",
        "section",
        "small",
        "source",
        "span",
        "strike",
        "strong",
        "sub",
        "summary",
        "sup",
        "table",
        "tbody",
        "td",
        "tfoot",
        "th",
        "thead",
        "time",
        "tr",
        "tt",
        "u",
        "ul",
        "var",
        "wbr",
    ];

    /// The default attributes of [`allowed_attributes`](Self::allowed_attributes).
    pub const DEFAULT_ATTRIBUTES: &'static [&'static str] = &[
        "abbr",
        "align",
        "alt",
        "axis",
        "bgcolor",
        "border",
        "cellpadding",
        "cellspacing",
        "cite",
        "class",
        "clear",
        "color",
        "cols",
        "colspan",
        "compact",
        "coords",
        "datetime",
        "dir",
        "face",
        "headers",
        "height",
        "href",
        "hreflang",
        "hspace",
        "id",
        "lang",
        "nowrap",
        "open",
        "rel",
        "rev",
        "reversed",
        "rowspan",
        "rules",
        "scope",
        "shape",
        "size",
        "sizes",
        "span",
        "src",
        "srcset",
        "start",
        "style",
        "summary",
        "target",
        "title",
        "type",
        "usemap",
        "valign",
        "value",
        "vspace",
        "width",
    ];

    /// The default attributes of [`url_attributes`](Self::url_attributes).
    pub const DEFAULT_URL_ATTRIBUTES: &'static [&'static str] = &[
        "action",
        "background",
        "cite",
        "data",
        "formaction",
        "href",
        "icon",
        "longdesc",
        "manifest",
        "ping",
        "poster",
        "profile",
        "src",
        "srcset",
        "usemap",
        "xlink:href",
    ];

    /// The default schemes of [`allowed_schemes`](Self::allowed_schemes).
    pub const DEFAULT_SCHEMES: &'static [&'static str] = &["http", "https", "mailto", "tel"];

    /// The default properties of [`allowed_css_properties`](Self::allowed_css_properties).
    pub const DEFAULT_CSS_PROPERTIES: &'static [&'static str] = &[
        "background-color",
        "border",
        "border-bottom",
        "border-bottom-color",
        "border-bottom-style",
        "border-bottom-width",
        "border-collapse",
        "border-color",
        "border-left",
        "border-left-color",
        "border-left-style",
        "border-left-width",
        "border-radius",
        "border-right",
        "border-right-color",
        "border-right-style",
        "border-right-width",
        "border-spacing",
        "border-style",
        "border-top",
        "border-top-color",
        "border-top-style",
        "border-top-width",
        "border-width",
        "caption-side",
        "clear",
        "color",
        "direction",
        "display",
        "float",
        "font",
        "font-family",
        "font-size",
        "font-style",
        "font-variant",
        "font-weight",
        "height",
        "letter-spacing",
        "line-height",
        "list-style-position",
        "list-style-type",
        "margin",
        "margin-bottom",
        "margin-left",
        "margin-right",
        "margin-top",
        "max-height",
        "max-width",
        "min-height",
        "min-width",
        "padding",
        "padding-bottom",
        "padding-left",
        "padding-right",
        "padding-top",
        "table-layout",
        "text-align",
        "text-decoration",
        "text-indent",
        "text-transform",
        "unicode-bidi",
        "vertical-align",
        "white-space",
        "width",
        "word-break",
        "word-spacing",
        "word-wrap",
    ];

    /// The default tags of [`removed_with_content`](Self::removed_with_content).
    pub const DEFAULT_REMOVED_WITH_CONTENT: &'static [&'static str] = &[
        "applet",
        "audio",
        "button",
        "canvas",
        "datalist",
        "embed",
        "frame",
        "frameset",
        "iframe",
        "math",
        "noembed",
        "noframes",
        "noscript",
        "object",
        "plaintext",
        "script",
        "select",
        "style",
        "svg",
        "template",
        "textarea",
        "title",
        "video",
        "xmp",
    ];
}

// ----- the entry points -----

impl Document {
    /// The whole document, sanitized with the default [`SanitizeOptions`]: safe to put in a page.
    ///
    /// - The result is written anew, never copied: kept tags by their lower-case names with their kept attributes in
    ///   double quotes, text and attribute values decoded and escaped, every opened element closed. Comments, end
    ///   tags without a start and broken markup give nothing.
    /// - Scripts, event handlers (`on*`), `javascript:` and other URLs with a scheme that is not allowed (also when
    ///   hidden: `JaVaScRiPt:`, `jav&#x09;ascript:`, control chars), CSS with `url()` or `expression()`, `svg`,
    ///   `math`, `style`, `template` and the other tags whose content a browser does not read as HTML are never
    ///   written.
    /// - A tag that is not allowed is left out and its text stays; script, style, form controls, frames, media and the
    ///   like are left out with their content ([`SanitizeOptions::removed_with_content`]).
    /// - With a page URL ([`Document::parse_with_url`]) relative links and images are made absolute.
    ///
    /// One pass over the tags as the parser recorded them; the time grows linearly with the size of the page.
    ///
    /// ```
    /// use fasthtmlparser::Document;
    ///
    /// let doc = Document::parse_with_url(
    ///     r#"<p onclick="steal()">Hi <a href="/about">there</a><script>alert(1)</script></p>"#,
    ///     "https://example.com/post/1",
    /// );
    /// assert_eq!(doc.sanitize(), r#"<p>Hi <a href="https://example.com/about">there</a></p>"#);
    /// ```
    pub fn sanitize(&self) -> String {
        self.sanitize_by(&DEFAULT_POLICY)
    }

    /// The whole document, sanitized with these options. See [`Document::sanitize`].
    pub fn sanitize_with(&self, options: &SanitizeOptions) -> String {
        self.sanitize_by(&Policy::new(options))
    }

    fn sanitize_by(&self, policy: &Policy<'_>) -> String {
        // A page that starts with "<?xml" is parsed as XML, without the rules by which HTML closes tags (a <p> before
        // a <div>). A browser reads the result as HTML, and there "<?xml ...>" is a comment: so is "<!xml ...>",
        // which keeps the parser in HTML.
        let src = self.source.as_str();
        let rest = src.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{FEFF}');
        if rest.len() >= 5 && rest.as_bytes()[..5].eq_ignore_ascii_case(b"<?xml") {
            let start = src.len() - rest.len();
            let html = format!("{}!{}", &src[..start + 1], &src[start + 2..]);
            let as_html = if self.url.is_empty() {
                Document::parse(html)
            } else {
                Document::parse_with_url(html, &self.url)
            };
            return as_html.sanitize_by(policy);
        }

        let mut w = Writer::new(self, policy, src.len());
        w.write(0, 0, usize::MAX, None, None);
        w.finish()
    }
}

impl Node<'_> {
    /// The tag with its content, sanitized with the default [`SanitizeOptions`]. The tag itself is kept only when it
    /// is allowed (a `body` gives its content). See [`Document::sanitize`].
    ///
    /// ```
    /// use fasthtmlparser::{Document, Tag, by};
    ///
    /// let doc = Document::parse("<div id=a onclick=x><p>one</p><script>x</script></div><p>two</p>");
    /// assert_eq!(doc.find(by(Tag::DIV)).unwrap().sanitize(), r#"<div id="a"><p>one</p></div>"#);
    /// ```
    pub fn sanitize(&self) -> String {
        self.sanitize_by(&DEFAULT_POLICY)
    }

    /// The tag with its content, sanitized with these options.
    pub fn sanitize_with(&self, options: &SanitizeOptions) -> String {
        self.sanitize_by(&Policy::new(options))
    }

    fn sanitize_by(&self, policy: &Policy<'_>) -> String {
        let d = self.data();
        let (start, end) = (d.start as usize, d.end as usize);
        let mut w = Writer::new(self.doc, policy, end + 1 - start);
        w.write(self.index(), start, end, None, None);
        w.finish()
    }
}

/// Untrusted HTML (a comment, a post, an e-mail) made safe to put in a page, with the default [`SanitizeOptions`].
/// Without a page URL: links stay relative. See [`Document::sanitize`].
///
/// ```
/// assert_eq!(
///     fasthtmlparser::sanitize_html(r#"<p onclick="steal()">Hi <script>alert(1)</script></p>"#),
///     "<p>Hi </p>"
/// );
/// ```
pub fn sanitize_html(html: &str) -> String {
    if html.is_empty() {
        return String::new();
    }
    Document::parse(html).sanitize()
}

/// [`sanitize_html`] with these options.
pub fn sanitize_html_with(html: &str, options: &SanitizeOptions) -> String {
    if html.is_empty() {
        return String::new();
    }
    Document::parse(html).sanitize_with(options)
}

// ----- the policy -----

/// Never written, whatever the options say: a browser does not read their content as HTML (raw text, foreign
/// content, a template), or they change how the rest of the page is read (base, meta, link).
const FORBIDDEN: [Tag; 19] = [
    Tag::SCRIPT,
    Tag::STYLE,
    Tag::TEMPLATE,
    Tag::NOSCRIPT,
    Tag::NOEMBED,
    Tag::NOFRAMES,
    Tag::XMP,
    Tag::PLAINTEXT,
    Tag::BASE,
    Tag::META,
    Tag::LINK,
    Tag::FRAME,
    Tag::FRAMESET,
    Tag::SVG,
    Tag::MATH,
    Tag::COMMENT,
    Tag::DOCTYPE,
    Tag::XML_DECLARATION,
    Tag::LISTING,
];

static DEFAULT_OPTIONS: LazyLock<SanitizeOptions> = LazyLock::new(SanitizeOptions::default);
static DEFAULT_POLICY: LazyLock<Policy<'static>> = LazyLock::new(|| Policy::new(&DEFAULT_OPTIONS));

/// [`SanitizeOptions`] read once per call: the known tags as flags, the sets in lower case (borrowed when they are
/// lower case already, as the default ones are).
pub(crate) struct Policy<'o> {
    allowed: [bool; TAG_COUNT],
    removed: [bool; TAG_COUNT],
    allowed_tags: Cow<'o, HashSet<String>>,
    removed_tags: Cow<'o, HashSet<String>>,
    attributes: Cow<'o, HashSet<String>>,
    url_attributes: Cow<'o, HashSet<String>>,
    schemes: Cow<'o, HashSet<String>>,
    css_properties: Cow<'o, HashSet<String>>,
    data_attributes: bool,
    data_images: bool,
    absolute_urls: bool,
    link_rel: Option<&'o str>,
    /// Used by the article extractor: lazy images get their real address, see Writer::lazy_source.
    pub(crate) lazy_images: bool,
}

/// Whether a name has a char that lower-casing changes.
fn has_upper(s: &str) -> bool {
    if s.is_ascii() {
        s.bytes().any(|c| c.is_ascii_uppercase())
    } else {
        s.chars().any(|c| c.is_uppercase())
    }
}

/// The set itself when its names are lower case, a lower-case copy otherwise.
fn lower_set(set: &HashSet<String>) -> Cow<'_, HashSet<String>> {
    if set.iter().any(|s| has_upper(s)) {
        Cow::Owned(set.iter().map(|s| s.to_lowercase()).collect())
    } else {
        Cow::Borrowed(set)
    }
}

/// Whether a set of lower-case names has this name, ignoring case.
fn has(set: &HashSet<String>, name: &str) -> bool {
    if has_upper(name) {
        set.contains(&name.to_lowercase())
    } else {
        set.contains(name)
    }
}

impl<'o> Policy<'o> {
    pub(crate) fn new(options: &'o SanitizeOptions) -> Policy<'o> {
        let mut p = Policy {
            allowed: [false; TAG_COUNT],
            removed: [false; TAG_COUNT],
            allowed_tags: lower_set(&options.allowed_tags),
            removed_tags: lower_set(&options.removed_with_content),
            attributes: lower_set(&options.allowed_attributes),
            url_attributes: lower_set(&options.url_attributes),
            schemes: lower_set(&options.allowed_schemes),
            css_properties: lower_set(&options.allowed_css_properties),
            data_attributes: options.allow_data_attributes,
            data_images: options.allow_data_images,
            absolute_urls: options.absolute_urls,
            link_rel: options
                .link_rel
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty()),
            lazy_images: false,
        };
        for name in p.allowed_tags.iter() {
            if let Some(t) = lookup_tag(name) {
                p.allowed[t.index()] = true;
            }
        }
        for name in p.removed_tags.iter() {
            if let Some(t) = lookup_tag(name) {
                p.removed[t.index()] = true;
            }
        }
        for t in FORBIDDEN {
            p.allowed[t.index()] = false;
        }
        p
    }

    /// Whether a custom tag (a name not in [`Tag`]) is kept: it is in the set and is a plain name.
    fn allows_custom(&self, name: &str) -> bool {
        has(&self.allowed_tags, name)
            && name.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
            && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
    }
}

// ----- the writer -----

/// How many open elements end_implied looks through for the one to end. The parser nests at most 512 deep; the bound
/// keeps markup nested deeper than that, or open elements that are not nested (thousands of unclosed `<font>`), from
/// making the pass quadratic.
const MAX_IMPLIED_SCAN: usize = 1024;

struct Frame<'d> {
    end: usize,
    inner_end: usize,
    key: i32,
    name: &'d str,
    closed: bool, // its end tag is already written: a tag the browser ends there was written inside it
}

/// Writes the allowed part of a document anew, in one pass over the tag list.
pub(crate) struct Writer<'d, 'p> {
    doc: &'d Document,
    src: &'d str,
    nodes: &'d [NodeData],
    policy: &'p Policy<'p>,
    buf: Vec<u8>,
    frames: Vec<Frame<'d>>,
    open_tables: i32, // written <table> elements that are open: the parts of a table are kept only in one
    open_by_key: Vec<i32>, // per Tag, the written elements that are open and not ended early
}

/// A part of a table: outside a table a browser drops these tags (and keeps their text), so they are written only
/// inside a table that is written.
fn is_table_part(key: i32) -> bool {
    key >= 0
        && matches!(
            Tag(key as u16),
            Tag::TR
                | Tag::TD
                | Tag::TH
                | Tag::TBODY
                | Tag::THEAD
                | Tag::TFOOT
                | Tag::CAPTION
                | Tag::COL
                | Tag::COLGROUP
        )
}

const TABLE: i32 = Tag::TABLE.0 as i32;

impl<'d, 'p> Writer<'d, 'p> {
    pub(crate) fn new(doc: &'d Document, policy: &'p Policy<'p>, capacity: usize) -> Self {
        Writer {
            doc,
            src: doc.source.as_str(),
            nodes: &doc.nodes,
            policy,
            buf: Vec::with_capacity(capacity.clamp(256, 1 << 20)),
            frames: Vec::with_capacity(32),
            open_tables: 0,
            open_by_key: vec![0; TAG_COUNT],
        }
    }

    pub(crate) fn finish(self) -> String {
        // only whole chars of the source and ASCII are written
        String::from_utf8(self.buf).expect("the result is valid UTF-8")
    }

    /// `src[start..=end]`: `first` is the first tag that starts in it. Tags marked in `excluded` are left out with
    /// their content; a kept tag with a name in `renames` is written by that name (it must be an allowed one).
    pub(crate) fn write(
        &mut self,
        first: usize,
        start: usize,
        end: usize,
        excluded: Option<&[bool]>,
        renames: Option<&[Option<&'d str>]>,
    ) {
        let nodes = self.nodes;
        let count = nodes.len();
        if self.src.is_empty() {
            return;
        }
        let end = end.min(self.src.len() - 1);
        if start > end {
            return;
        }

        let base = self.frames.len();
        let mut pos = start;
        let mut i = first;
        while i < count {
            let node = &nodes[i];
            let tag_start = node.start as usize;
            if tag_start > end {
                break;
            }

            while self.frames.len() > base && self.frames[self.frames.len() - 1].end < tag_start {
                pos = self.close(pos);
            }
            self.text(pos, tag_start);

            let container = node.inner_start > 0 && node.inner_end > 0;
            pos = if container {
                node.inner_start as usize
            } else {
                node.end as usize + 1
            };

            let key = node.key as i32;
            let custom = if key < 0 && node.custom != NO_CUSTOM {
                Some(&*self.doc.custom_names[node.custom as usize])
            } else {
                None
            };
            let skip;
            if excluded.is_some_and(|e| e[i]) || !is_element(key, custom) {
                skip = true;
            } else if (if key >= 0 {
                self.policy.allowed[key as usize]
            } else {
                self.policy.allows_custom(custom.unwrap_or(""))
            }) && (self.open_tables > 0 || !is_table_part(key))
            {
                let renamed = renames.and_then(|r| r[i]);
                let name: &'d str = renamed.unwrap_or_else(|| {
                    if key >= 0 {
                        TAG_NAMES[key as usize]
                    } else {
                        custom.unwrap_or("")
                    }
                });
                let name_key = match renamed {
                    Some(r) if key >= 0 => lookup_tag(r).map_or(key, |t| t.0 as i32),
                    _ => key,
                };
                self.end_implied(name_key, base);
                self.open_tag(name, key, node);

                if key >= 0 && TABLES.void_tags[key as usize] {
                    skip = true; // nothing is written inside a void element
                } else if container {
                    self.frames.push(Frame {
                        end: node.end as usize,
                        inner_end: node.inner_end as usize,
                        key: name_key,
                        name,
                        closed: false,
                    });
                    if name_key >= 0 {
                        self.open_by_key[name_key as usize] += 1;
                    }
                    if name_key == TABLE {
                        self.open_tables += 1;
                    }
                    skip = false;
                } else {
                    // not closed and with no content (<p> at the end of the page, <div/>): closed right away
                    self.end_tag(name);
                    skip = true;
                }
            } else {
                // left out; its content stays unless it is one of the tags removed with it
                skip = if key >= 0 {
                    self.policy.removed[key as usize]
                } else {
                    has(&self.policy.removed_tags, custom.unwrap_or(""))
                };
            }

            if skip {
                let node_end = node.end as usize;
                pos = pos.max(node_end + 1);
                while i + 1 < count && nodes[i + 1].start as usize <= node_end {
                    i += 1;
                }
            }
            i += 1;
        }

        while self.frames.len() > base {
            pos = self.close(pos);
        }
        self.text(pos, end + 1);
    }

    /// Writes the end tags that a browser puts before a tag of `key`: a block ends an open `<p>`, an `<li>` the open
    /// `<li>`, with the elements inside them. The parser ended them already, unless a tag between them that stops the
    /// rule (a `<td>` out of a table, a `<button>`) is left out of the result: then they are ended here, as a browser
    /// that reads the result will end them.
    fn end_implied(&mut self, key: i32, base: usize) {
        if key < 0 {
            return;
        }
        let (p_rule, rule) = implied_ends(key as usize);
        for rule in [p_rule, rule].into_iter().flatten() {
            // mostly no target is open, and the stack is not looked through
            if rule.target_keys.iter().any(|&k| self.open_by_key[k] > 0) {
                self.end_implied_by(rule, base);
            }
        }
    }

    fn end_implied_by(&mut self, rule: &Rule, base: usize) {
        let count = self.frames.len();
        let last = base.max(count.saturating_sub(MAX_IMPLIED_SCAN));
        for j in (last..count).rev() {
            let frame = &self.frames[j];
            if frame.closed || frame.key < 0 {
                continue;
            }
            let key = frame.key as usize;
            if rule.targets[key] {
                for k in (j..count).rev() {
                    let inner = &mut self.frames[k];
                    if inner.closed {
                        continue;
                    }
                    inner.closed = true;
                    let (inner_key, name) = (inner.key, inner.name);
                    if inner_key >= 0 {
                        self.open_by_key[inner_key as usize] -= 1;
                    }
                    if inner_key == TABLE {
                        self.open_tables -= 1;
                    }
                    self.end_tag(name);
                }
                return;
            }
            if rule.stops[key] {
                return;
            }
        }
    }

    fn close(&mut self, pos: usize) -> usize {
        let frame = self.frames.pop().expect("an open frame");
        self.text(pos, frame.inner_end + 1);
        if !frame.closed {
            if frame.key >= 0 {
                self.open_by_key[frame.key as usize] -= 1;
            }
            if frame.key == TABLE {
                self.open_tables -= 1;
            }
            self.end_tag(frame.name);
        }
        pos.max(frame.end + 1)
    }

    fn end_tag(&mut self, name: &str) {
        self.buf.extend_from_slice(b"</");
        self.buf.extend_from_slice(name.as_bytes());
        self.buf.push(b'>');
    }

    // ----- text -----

    /// `src[from..to]` as text: what is left of markup in it (end tags, a tag the parser did not record, a tag cut
    /// off at the end) is dropped, character references are decoded, and '&', '<', '>' and U+00A0 are written as
    /// references.
    fn text(&mut self, from: usize, to: usize) {
        let to = to.min(self.src.len());
        if to <= from {
            return;
        }
        let text = &self.src.as_bytes()[from..to];
        let buf = &mut self.buf;
        buf.reserve(text.len() + 16);

        let mut i = 0;
        while i < text.len() {
            let run = i;
            while i < text.len() && !TEXT_SPECIAL[text[i] as usize] {
                i += 1;
            }
            buf.extend_from_slice(&text[run..i]);
            if i >= text.len() {
                return;
            }

            match text[i] {
                b'<' => {
                    if is_markup_start(text, i) {
                        match memchr::memchr(b'>', &text[i + 1..]) {
                            None => return, // an unfinished tag: the rest is markup
                            Some(close) => {
                                i += close + 2;
                                continue;
                            }
                        }
                    }
                    buf.extend_from_slice(b"&lt;");
                }
                b'&' => {
                    let after = &text[i + 1..];
                    if after.first() == Some(&b'#') {
                        if let Some((n, c)) = match_numeric(after) {
                            escape_char(buf, c);
                            i += n + 1;
                            continue;
                        }
                    } else if let Some((n, value)) = match_named(after, false) {
                        for c in value.chars() {
                            escape_char(buf, c);
                        }
                        i += n + 1;
                        continue;
                    }
                    buf.extend_from_slice(b"&amp;");
                }
                b'>' => buf.extend_from_slice(b"&gt;"),
                b'\r' => {
                    // a browser reads CR LF and a lone CR as LF
                    if i + 1 >= text.len() || text[i + 1] != b'\n' {
                        buf.push(b'\n');
                    }
                }
                _ => {
                    // 0xC2: U+00A0 when 0xA0 follows
                    if i + 1 < text.len() && text[i + 1] == 0xA0 {
                        buf.extend_from_slice(b"&nbsp;");
                        i += 1;
                    } else {
                        buf.push(0xC2);
                    }
                }
            }
            i += 1;
        }
    }

    // ----- tags and attributes -----

    fn open_tag(&mut self, name: &str, key: i32, node: &NodeData) {
        self.buf.push(b'<');
        self.buf.extend_from_slice(name.as_bytes());

        let src = self.src;
        let open_end = if node.inner_start > 0 && node.inner_end > 0 {
            node.inner_start as usize - 1
        } else {
            node.end as usize
        };
        let mut scanner = Scanner::new(src, node.start as usize, open_end);

        let is_link = key == Tag::A.0 as i32;
        let is_image = key == Tag::IMG.0 as i32;
        let mut has_href = false;

        // Where the names written start in the result, to write each one once: a browser keeps the first of the same
        // name.
        let mut written = [0usize; 32];
        let mut written_count = 0;

        let lazy_source = if is_image && self.policy.lazy_images {
            lazy_source(src, node.start as usize, open_end)
        } else {
            None
        };

        while let Some((raw_name, raw_value)) = scanner.next() {
            if !is_attribute_name(raw_name) {
                continue;
            }
            let nb = raw_name.as_bytes();
            if nb.len() >= 2 && nb[0] | 0x20 == b'o' && nb[1] | 0x20 == b'n' {
                continue; // event handlers
            }
            if raw_name.eq_ignore_ascii_case("srcdoc") {
                continue;
            }
            if is_link && self.policy.link_rel.is_some() && raw_name.eq_ignore_ascii_case("rel") {
                continue;
            }

            let data = nb.len() > 5 && nb[..5].eq_ignore_ascii_case(b"data-");
            if !(data && self.policy.data_attributes) && !has(&self.policy.attributes, raw_name) {
                continue;
            }
            if self.seen(raw_name, &written[..written_count]) {
                continue;
            }

            let value: Option<Cow<'_, str>>;
            if is_image && lazy_source.is_some() && raw_name.eq_ignore_ascii_case("src") {
                match self.check_url(lazy_source.as_deref().unwrap_or(""), true) {
                    Some(v) => value = Some(Cow::Owned(v)),
                    None => continue,
                }
            } else if raw_name.eq_ignore_ascii_case("style") {
                match raw_value
                    .and_then(|v| sanitize_style(&decode_value(v), &self.policy.css_properties))
                {
                    Some(v) => value = Some(Cow::Owned(v)),
                    None => continue,
                }
            } else if has(&self.policy.url_attributes, raw_name) {
                let Some(raw) = raw_value else { continue };
                let decoded = decode_value(raw);
                let checked = if raw_name.eq_ignore_ascii_case("srcset") {
                    self.check_srcset(&decoded)
                } else {
                    self.check_url(&decoded, is_image && raw_name.eq_ignore_ascii_case("src"))
                };
                match checked {
                    Some(v) => value = Some(Cow::Owned(v)),
                    None => continue,
                }
                if is_link && raw_name.eq_ignore_ascii_case("href") {
                    has_href = true;
                }
            } else {
                value = raw_value.map(decode_value);
            }

            if written_count < written.len() {
                written[written_count] = self.buf.len() + 1;
                written_count += 1;
            }
            write_attribute(&mut self.buf, raw_name, value.as_deref());
        }

        if let Some(lazy) = &lazy_source {
            if !self.seen("src", &written[..written_count]) {
                if let Some(v) = self.check_url(lazy, true) {
                    write_attribute(&mut self.buf, "src", Some(&v));
                }
            }
        }

        if is_link && has_href {
            if let Some(rel) = self.policy.link_rel {
                write_attribute(&mut self.buf, "rel", Some(rel));
            }
        }

        self.buf.push(b'>');
    }

    /// Whether an attribute of this name is already written in this tag: `written` holds where the name of each one
    /// starts in the result (names are written in lower case).
    fn seen(&self, name: &str, written: &[usize]) -> bool {
        let buf = &self.buf;
        let n = name.len();
        written.iter().any(|&p| {
            p + n <= buf.len()
                && buf[p..p + n].eq_ignore_ascii_case(name.as_bytes())
                && (p + n == buf.len() || buf[p + n] == b'=' || buf[p + n] == b' ')
        })
    }

    // ----- URLs -----

    /// The URL to write, or None to leave the attribute out: a URL with a scheme must have an allowed one; a relative
    /// URL is kept, made absolute when the options ask for it and the page has an address.
    fn check_url(&self, decoded: &str, image_source: bool) -> Option<String> {
        // As a browser reads a URL: no leading and trailing C0 controls and spaces, no tabs and line breaks anywhere.
        let url = decoded.trim_matches(|c: char| c <= ' ');
        let value: String = if url.bytes().any(|c| matches!(c, b'\t' | b'\n' | b'\r')) {
            url.chars()
                .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
                .collect()
        } else {
            url.to_string()
        };
        if value.is_empty() {
            return Some(value);
        }

        match scheme(&value) {
            SchemeKind::Invalid => None,
            SchemeKind::Present(colon) => {
                let scheme = &value[..colon];
                if has(&self.policy.schemes, scheme)
                    || image_source
                        && self.policy.data_images
                        && scheme.eq_ignore_ascii_case("data")
                        && is_data_image(&value)
                {
                    Some(value)
                } else {
                    None
                }
            }
            SchemeKind::Relative => Some(if self.policy.absolute_urls {
                self.absolute(value)
            } else {
                value
            }),
        }
    }

    fn absolute(&self, relative: String) -> String {
        let Some(base) = &self.doc.base else {
            return relative;
        };
        match resolve(&relative, base) {
            // made from the page's own address, so its scheme is the page's: still checked, as every other one is
            Some(absolute) => match scheme(&absolute) {
                SchemeKind::Present(colon) if has(&self.policy.schemes, &absolute[..colon]) => {
                    absolute
                }
                _ => relative,
            },
            None => relative,
        }
    }

    /// The candidates of a srcset with an allowed URL, joined with ", "; None when none is left.
    fn check_srcset(&self, srcset: &str) -> Option<String> {
        let mut parts: Vec<String> = Vec::new();
        let s = srcset;
        let b = s.as_bytes();
        let mut i = 0;
        let ws_at = |i: usize| s[i..].chars().next().is_some_and(char::is_whitespace);
        let next = |i: usize| i + s[i..].chars().next().map_or(1, char::len_utf8);
        while i < b.len() {
            while i < b.len() && (b[i] == b',' || ws_at(i)) {
                i = next(i);
            }
            if i >= b.len() {
                break;
            }

            let url_start = i;
            while i < b.len() && !ws_at(i) {
                i = next(i);
            }
            let mut url = &s[url_start..i];
            let mut descriptor = "";
            if url.ends_with(',') {
                url = url.trim_end_matches(',');
            } else {
                let descriptor_start = i;
                while i < b.len() && b[i] != b',' {
                    i += 1;
                }
                descriptor = s[descriptor_start..i].trim();
            }

            if url.is_empty() {
                continue;
            }
            // a data: URL holds commas: its candidate cannot be split from the next one safely
            if url.len() >= 5 && url.as_bytes()[..5].eq_ignore_ascii_case(b"data:") {
                break;
            }

            if let Some(checked) = self.check_url(url, false) {
                if !checked.is_empty() {
                    parts.push(if descriptor.is_empty() {
                        checked
                    } else {
                        format!("{checked} {descriptor}")
                    });
                }
            }
        }
        (!parts.is_empty()).then(|| parts.join(", "))
    }
}

/// A tag the result can hold: not a comment, a doctype or another declaration.
fn is_element(key: i32, custom: Option<&str>) -> bool {
    if key >= 0 {
        let t = Tag(key as u16);
        t != Tag::COMMENT && t != Tag::DOCTYPE && t != Tag::XML_DECLARATION
    } else {
        custom.is_some_and(|n| !n.is_empty() && !n.starts_with(['!', '?']))
    }
}

/// The bytes that end a run of plain text: '<', '&', '>', CR, and 0xC2 (the first byte of U+00A0).
static TEXT_SPECIAL: [bool; 256] = {
    let mut t = [false; 256];
    t[b'<' as usize] = true;
    t[b'&' as usize] = true;
    t[b'>' as usize] = true;
    t[b'\r' as usize] = true;
    t[0xC2] = true;
    t
};

/// The bytes escaped in an attribute value: '&', '<', '>', '"', NUL, and 0xC2 (the first byte of U+00A0).
static ATTRIBUTE_SPECIAL: [bool; 256] = {
    let mut t = [false; 256];
    t[b'<' as usize] = true;
    t[b'&' as usize] = true;
    t[b'>' as usize] = true;
    t[b'"' as usize] = true;
    t[0] = true;
    t[0xC2] = true;
    t
};

fn escape_char(buf: &mut Vec<u8>, c: char) {
    match c {
        '&' => buf.extend_from_slice(b"&amp;"),
        '<' => buf.extend_from_slice(b"&lt;"),
        '>' => buf.extend_from_slice(b"&gt;"),
        '"' => buf.extend_from_slice(b"&quot;"),
        '\u{A0}' => buf.extend_from_slice(b"&nbsp;"),
        '\0' => buf.extend_from_slice("\u{FFFD}".as_bytes()),
        _ => {
            let mut tmp = [0u8; 4];
            buf.extend_from_slice(c.encode_utf8(&mut tmp).as_bytes());
        }
    }
}

fn write_attribute(buf: &mut Vec<u8>, name: &str, value: Option<&str>) {
    buf.push(b' ');
    buf.extend(name.bytes().map(|c| c.to_ascii_lowercase()));
    let Some(value) = value else { return };

    buf.extend_from_slice(b"=\"");
    let v = value.as_bytes();
    let mut i = 0;
    while i < v.len() {
        let run = i;
        while i < v.len() && !ATTRIBUTE_SPECIAL[v[i] as usize] {
            i += 1;
        }
        buf.extend_from_slice(&v[run..i]);
        if i >= v.len() {
            break;
        }
        match v[i] {
            0xC2 if i + 1 < v.len() && v[i + 1] == 0xA0 => {
                buf.extend_from_slice(b"&nbsp;");
                i += 2;
            }
            0xC2 => {
                buf.push(0xC2);
                i += 1;
            }
            c => {
                escape_char(buf, c as char);
                i += 1;
            }
        }
    }
    buf.push(b'"');
}

fn is_attribute_name(name: &str) -> bool {
    let b = name.as_bytes();
    !b.is_empty()
        && b[0].is_ascii_alphabetic()
        && b.iter()
            .all(|&c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b':' | b'.'))
}

fn decode_value(raw: &str) -> Cow<'_, str> {
    if needs_decoding(raw) {
        decode(raw, true)
    } else {
        Cow::Borrowed(raw)
    }
}

/// The attributes of an opening tag, read as the .NET AttributeScanner reads them: names and unquoted values end at
/// any Unicode whitespace.
pub(crate) struct Scanner<'s> {
    src: &'s str,
    end: usize, // the '>' of the opening tag
    pos: usize,
}

/// The byte length of the whitespace char at `i` (char.IsWhiteSpace), 0 when there is none.
#[inline]
fn space_len(s: &str, i: usize) -> usize {
    let c = s.as_bytes()[i];
    if c < 0x80 {
        return usize::from(matches!(c, b' ' | b'\t'..=b'\r'));
    }
    if c & 0xC0 == 0x80 {
        return 0; // inside a char
    }
    match s[i..].chars().next() {
        Some(ch) if ch.is_whitespace() => ch.len_utf8(),
        _ => 0,
    }
}

impl<'s> Scanner<'s> {
    pub(crate) fn new(src: &'s str, tag_start: usize, open_end: usize) -> Self {
        let end = open_end.min(src.len());
        let b = src.as_bytes();
        let mut i = tag_start + 1; // skip '<' and the name
        while i < end && space_len(src, i) == 0 && b[i] != b'/' && b[i] != b'>' {
            i += 1;
        }
        Scanner { src, end, pos: i }
    }

    fn skip_spaces(&self, mut p: usize) -> usize {
        while p < self.end {
            let n = space_len(self.src, p);
            if n == 0 {
                break;
            }
            p += n;
        }
        p
    }

    /// The next attribute: its name and raw value (None without '=').
    pub(crate) fn next(&mut self) -> Option<(&'s str, Option<&'s str>)> {
        let b = self.src.as_bytes();
        loop {
            loop {
                if self.pos < self.end && b[self.pos] == b'/' {
                    self.pos += 1;
                    continue;
                }
                let p = self.skip_spaces(self.pos);
                if p == self.pos {
                    break;
                }
                self.pos = p;
            }
            if self.pos >= self.end {
                return None;
            }

            let name_start = self.pos;
            while self.pos < self.end {
                let c = b[self.pos];
                if c == b'=' || c == b'/' || c == b'>' || space_len(self.src, self.pos) > 0 {
                    break;
                }
                self.pos += 1;
            }
            if self.pos == name_start {
                self.pos += 1; // a stray '=': skip it
                continue;
            }
            let name = &self.src[name_start..self.pos];

            let mut p = self.skip_spaces(self.pos);
            if p >= self.end || b[p] != b'=' {
                return Some((name, None));
            }
            p = self.skip_spaces(p + 1);
            if p < self.end && (b[p] == b'"' || b[p] == b'\'') {
                let vs = p + 1;
                return Some(match memchr::memchr(b[p], &b[vs..self.end]) {
                    None => {
                        self.pos = self.end;
                        (name, Some(&self.src[vs..self.end]))
                    }
                    Some(close) => {
                        self.pos = vs + close + 1;
                        (name, Some(&self.src[vs..vs + close]))
                    }
                });
            }
            let vs = p;
            while p < self.end && space_len(self.src, p) == 0 {
                p += 1;
            }
            self.pos = p;
            return Some((name, Some(&self.src[vs..p])));
        }
    }
}

/// The address of a lazy image (data-src, data-original, ...) when its src is missing or a placeholder (a data: URL,
/// a "blank" or "loading" picture). None when the image has its own.
fn lazy_source(src: &str, tag_start: usize, open_end: usize) -> Option<String> {
    let mut scanner = Scanner::new(src, tag_start, open_end);
    let (mut own, mut lazy): (Option<String>, Option<String>) = (None, None);
    while let Some((name, value)) = scanner.next() {
        let Some(value) = value.filter(|v| !v.is_empty()) else {
            continue;
        };
        if name.eq_ignore_ascii_case("src") {
            if own.is_none() {
                own = Some(decode_value(value).into_owned());
            }
        } else if lazy.is_none()
            && [
                "data-src",
                "data-original",
                "data-lazy-src",
                "data-lazy",
                "data-url",
                "data-hi-res-src",
            ]
            .iter()
            .any(|n| name.eq_ignore_ascii_case(n))
        {
            let decoded = decode_value(value);
            let decoded = decoded.trim();
            if !decoded.is_empty() && !starts_with_fold(decoded, "data:") {
                lazy = Some(decoded.to_string());
            }
        }
    }

    let lazy = lazy?;
    let own = match own {
        Some(s) if !s.trim().is_empty() => s,
        _ => return Some(lazy),
    };
    let s = fold(own.trim());
    let placeholder = s.starts_with("data:")
        || ["blank", "placeholder", "loading", "lazy", "spacer", "pixel"]
            .iter()
            .any(|w| s.contains(w));
    placeholder.then_some(lazy)
}

fn starts_with_fold(s: &str, prefix: &str) -> bool {
    s.len() >= prefix.len() && s.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

enum SchemeKind {
    Relative,
    Present(usize), // the position of the ':'
    Invalid,
}

/// A scheme is letters, digits, '+', '-' and '.' after a letter, up to a ':' that comes before any '/', '?' or '#'.
/// A ':' there after anything else makes the URL invalid here (left out), so no browser can read a scheme in it.
fn scheme(url: &str) -> SchemeKind {
    let b = url.as_bytes();
    let mut plain = b[0].is_ascii_alphabetic();
    for (i, &c) in b.iter().enumerate() {
        match c {
            b':' => {
                return if plain && i > 0 {
                    SchemeKind::Present(i)
                } else {
                    SchemeKind::Invalid
                }
            }
            b'/' | b'?' | b'#' => return SchemeKind::Relative,
            _ => {
                if !(c.is_ascii_alphanumeric() || matches!(c, b'+' | b'-' | b'.')) {
                    plain = false;
                }
            }
        }
    }
    SchemeKind::Relative
}

const DATA_IMAGE_TYPES: [&str; 9] = [
    "image/png",
    "image/gif",
    "image/jpeg",
    "image/jpg",
    "image/webp",
    "image/avif",
    "image/bmp",
    "image/x-icon",
    "image/vnd.microsoft.icon",
];

fn is_data_image(url: &str) -> bool {
    let rest = &url.as_bytes()[5..];
    DATA_IMAGE_TYPES.iter().any(|t| {
        rest.len() > t.len()
            && rest[..t.len()].eq_ignore_ascii_case(t.as_bytes())
            && matches!(rest[t.len()], b';' | b',')
    })
}

// ----- CSS -----

/// The declarations of a style attribute with an allowed property and a plain value, as "name: value; ...". A value
/// is plain when it has no backslash (no CSS escapes), no comment, no '<', no ';' in quotes, its quotes are paired,
/// and it calls no function that loads or runs something (url, image, expression, ...).
fn sanitize_style(css: &str, properties: &HashSet<String>) -> Option<String> {
    let mut result: Option<String> = None;
    for declaration in css.split(';') {
        let Some(colon) = declaration.find(':') else {
            continue;
        };
        if colon == 0 {
            continue;
        }
        let name = declaration[..colon].trim();
        let value = declaration[colon + 1..].trim();
        if name.is_empty()
            || value.is_empty()
            || !name.bytes().all(|c| c.is_ascii_alphabetic() || c == b'-')
            || !has(properties, name)
            || !is_plain_css_value(value)
        {
            continue;
        }
        let r = result.get_or_insert_with(String::new);
        if !r.is_empty() {
            r.push_str("; ");
        }
        r.push_str(&name.to_ascii_lowercase());
        r.push_str(": ");
        r.push_str(value);
    }
    result
}

const FORBIDDEN_CSS: [&str; 10] = [
    "url",
    "image",
    "expression",
    "element(",
    "paint(",
    "binding",
    "behavior",
    "javascript",
    "vbscript",
    "src(",
];

fn is_plain_css_value(value: &str) -> bool {
    let (mut singles, mut doubles) = (0, 0);
    for c in value.chars() {
        if c.is_ascii_alphanumeric()
            || matches!(
                c,
                ' ' | '#' | '%' | '.' | ',' | '(' | ')' | '-' | '+' | '!' | '/' | '_'
            )
        {
            continue;
        }
        match c {
            '\'' => singles += 1,
            '"' => doubles += 1,
            // a font name in another script (char.IsLetter: a char outside the BMP is a surrogate pair there)
            _ if c as u32 > 127 && in_table(&LETTER, c) => {}
            _ => return false,
        }
    }
    if singles % 2 != 0 || doubles % 2 != 0 || value.contains("/*") {
        return false;
    }
    let folded = fold(value);
    !FORBIDDEN_CSS.iter().any(|f| folded.contains(f))
}

/// The text in lower case as .NET's OrdinalIgnoreCase compares it with ASCII: also 'ı' (U+0131) and 'ſ' (U+017F),
/// which upper-case to 'I' and 'S'.
fn fold(s: &str) -> Cow<'_, str> {
    if s.bytes().all(|c| !c.is_ascii_uppercase() && c < 0x80) {
        return Cow::Borrowed(s);
    }
    Cow::Owned(
        s.chars()
            .map(|c| match c {
                '\u{131}' => 'i',
                '\u{17F}' => 's',
                _ => c.to_ascii_lowercase(),
            })
            .collect(),
    )
}
