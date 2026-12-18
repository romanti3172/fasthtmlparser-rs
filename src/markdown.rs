//! HTML → Markdown (CommonMark with the GitHub tables, strikethrough and task lists) in one pass over the tag list:
//! a port of z3l.FastHtmlParser's `MarkdownConverter`, with the same output byte for byte.
//!
//! The tags are read as the parser recorded them, in document order; the text is what the source has between them.
//! Elements that end with something (a block, a list item, `**`) are kept on a stack of frames, by their position
//! in the source; all others (span, font, custom tags) need nothing: their end tags are skipped as markup in the text.
//! What is written before a piece of content (a line break, a blank line, the indent of a list, its marker, `**`)
//! is only noted and written when the content comes, so empty elements give nothing and no line ends with a space.
//! The time and the size of the result grow linearly with the page on any markup.
//!
//! .NET reads the page a UTF-16 char at a time: a char outside the BMP is two surrogates there. Where that decides
//! something (whether a char is punctuation, a letter or a space) the functions below give the answer .NET gives
//! for the surrogate: punctuation for the rules of emphasis, nothing else.

use std::borrow::Cow;
use std::mem::take;

use crate::attributes::AttrScanner;
use crate::chars::{index_byte, index_fold, slice};
use crate::decode::{decode, match_named, match_numeric, needs_decoding};
use crate::links::correct_link;
use crate::markdown_chars::{LETTER_OR_DIGIT, PUNCTUATION_OR_SYMBOL};
use crate::names::TAG_COUNT;
use crate::parse::{is_markup_start, raw_text_end};
use crate::text::skip_markup;
use crate::{Document, Node, NodeData, Tag};

/// What [`Document::markdown_with`] keeps of a page besides its text.
///
/// ```
/// use fasthtmlparser::{Document, MarkdownOptions};
///
/// let doc = Document::parse(r#"<p>See <a href="/a">the <b>docs</b></a> <img src="i.png" alt="pic"></p>"#);
/// let text = MarkdownOptions { links: false, images: false };  // less to read for a language model
/// assert_eq!(doc.markdown_with(text), "See the **docs**");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MarkdownOptions {
    /// Links are written as `[text](address)`; `false` keeps only their text. Default: `true`.
    pub links: bool,
    /// Images are written as `![alt](address)`; `false` leaves them out. Default: `true`.
    pub images: bool,
}

impl Default for MarkdownOptions {
    fn default() -> Self {
        MarkdownOptions {
            links: true,
            images: true,
        }
    }
}

impl Document {
    /// The whole document as Markdown: headings, lists, links, images, tables, code blocks, quotes and emphasis
    /// (CommonMark with the GitHub tables, strikethrough and task lists).
    ///
    /// - Only what a browser shows is text: `head`, `script`, `style`, `noscript`, `template`, comments, `svg` and
    ///   form controls are left out.
    /// - Whitespace is collapsed as a browser collapses it; lines end with LF, and the result has no line break at
    ///   its start or end.
    /// - Text is escaped only where Markdown would read it as its own: `snake_case`, `2 * 3` and `[1]` stay as they
    ///   are, `*text*` or a line that starts with `#` or `1.` get a backslash.
    /// - Links and images are absolute when the document has a page URL ([`Document::parse_with_url`]), as
    ///   [`Node::href`] gives them; a link without an address, with `#` or with a script is written as its text.
    /// - A table of data is written as a table (`colspan` and `rowspan` as empty cells, an empty heading row when it
    ///   has none); a table used for the layout of a page as the blocks in its cells.
    ///
    /// The conversion reads the tags as the parser recorded them and makes no object per tag; its time grows
    /// linearly with the size of the page on any markup.
    ///
    /// ```
    /// use fasthtmlparser::Document;
    ///
    /// let doc = Document::parse_with_url(
    ///     r#"<h2>Title</h2><p>Some <b>bold</b> text and <a href="/about">a link</a>.</p><ul><li>one</li><li>two</li></ul>"#,
    ///     "https://example.com/blog/post",
    /// );
    /// assert_eq!(
    ///     doc.markdown(),
    ///     "## Title\n\nSome **bold** text and [a link](https://example.com/about).\n\n- one\n- two"
    /// );
    /// ```
    pub fn markdown(&self) -> String {
        self.markdown_with(MarkdownOptions::default())
    }

    /// The whole document as Markdown, with the links and images the options keep.
    pub fn markdown_with(&self, options: MarkdownOptions) -> String {
        convert(self, 0, None, 0, usize::MAX, options)
    }
}

impl Node<'_> {
    /// The tag as Markdown: the tag itself with its content, so a heading gives `## Title`, a link
    /// `[text](address)`, a table a table; "" when nothing in it is shown. See [`Document::markdown`].
    ///
    /// ```
    /// use fasthtmlparser::{Document, Tag, by};
    ///
    /// let doc = Document::parse("<div><table><tr><th>k</th><th>v</th></tr><tr><td>1</td><td>2</td></tr></table></div>");
    /// assert_eq!(doc.find(by(Tag::TABLE)).unwrap().markdown(), "| k | v |\n| --- | --- |\n| 1 | 2 |");
    /// ```
    pub fn markdown(&self) -> String {
        self.markdown_with(MarkdownOptions::default())
    }

    /// The tag as Markdown, with the links and images the options keep.
    pub fn markdown_with(&self, options: MarkdownOptions) -> String {
        let d = self.data();
        let index = self.index();
        convert(
            self.doc,
            index,
            Some(index),
            d.start as usize,
            d.end as usize,
            options,
        )
    }
}

/// An HTML fragment or page as Markdown, without a page URL: links stay as they are written.
/// To make them absolute, parse the page with its URL: `Document::parse_with_url(html, url).markdown()`.
///
/// ```
/// assert_eq!(
///     fasthtmlparser::html_to_markdown("<h2>Title</h2><p>Some <b>bold</b> text</p>"),
///     "## Title\n\nSome **bold** text"
/// );
/// ```
pub fn html_to_markdown(html: &str) -> String {
    html_to_markdown_with(html, MarkdownOptions::default())
}

/// [`html_to_markdown`] with the links and images the options keep.
pub fn html_to_markdown_with(html: &str, options: MarkdownOptions) -> String {
    if html.is_empty() {
        return String::new();
    }
    Document::parse(html).markdown_with(options)
}

/// The Markdown of `source[start..=end]`; `first` is the first tag that starts in it, `root` the tag that was asked for.
fn convert(
    doc: &Document,
    first: usize,
    root: Option<usize>,
    start: usize,
    end: usize,
    options: MarkdownOptions,
) -> String {
    let src = doc.source.as_str();
    if src.is_empty() {
        return String::new();
    }
    let end = end.min(src.len() - 1);
    if start > end {
        return String::new();
    }

    let mut c = Converter::new(doc, options, utf16_len(&src.as_bytes()[start..=end]));
    c.run(first, root, start, end);
    // only whole chars of the source and ASCII are written, and only ASCII is taken away or replaced
    String::from_utf8(c.buf).expect("Markdown is valid UTF-8")
}

/// The length of UTF-8 text in UTF-16 chars, as .NET counts the page.
fn utf16_len(b: &[u8]) -> usize {
    b.iter()
        .map(|&c| usize::from(c & 0xC0 != 0x80) + usize::from(c >= 0xF0))
        .sum()
}

// ----- what a tag is in Markdown -----

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
enum Kind {
    Inline, // span, font, label, custom tags, ...: only its content counts
    Skip,   // script, style, head, svg, select, ...: nothing of it is text of the page
    Block,  // div, p, section, ...: a paragraph of its own
    Heading,

    // inline pairs, in this order (see Converter::wraps)
    Strong,
    Em,
    Del,
    Sub,
    Sup,
    Quote,
    Link,

    Image,
    Code, // code, kbd, samp, tt
    Pre,  // pre, listing, xmp, plaintext
    Br,
    Hr,
    List, // ul, menu, dir
    OrderedList,
    ListItem,
    Blockquote,
    Term,       // dt
    Definition, // dd
    Table,
    TableRow,
    TableCell, // td, th
    TablePart, // thead, tbody, tfoot
    Caption,
    Input,
}

/// The kind of every known tag, by its key.
static KINDS: [Kind; TAG_COUNT] = build_kinds();

const fn build_kinds() -> [Kind; TAG_COUNT] {
    const GROUPS: [(Kind, &[Tag]); 23] = [
        (
            Kind::Skip,
            &[
                // not shown by a browser
                Tag::HEAD,
                Tag::TITLE,
                Tag::SCRIPT,
                Tag::STYLE,
                Tag::NOSCRIPT,
                Tag::TEMPLATE,
                Tag::NOFRAMES,
                Tag::NOEMBED,
                Tag::COMMENT,
                Tag::DOCTYPE,
                Tag::XML_DECLARATION,
                Tag::META,
                Tag::LINK,
                Tag::BASE,
                Tag::BASEFONT,
                Tag::BGSOUND,
                Tag::PARAM,
                Tag::SOURCE,
                Tag::TRACK,
                Tag::COL,
                Tag::COLGROUP,
                Tag::DATALIST,
                Tag::WBR,
                Tag::AREA,
                Tag::MAP,
                Tag::FRAME,
                Tag::FRAMESET,
                Tag::NEXTID,
                Tag::SPACER,
                // shown, but not as text: pictures, players, form controls
                Tag::SVG,
                Tag::CANVAS,
                Tag::IFRAME,
                Tag::EMBED,
                Tag::OBJECT,
                Tag::APPLET,
                Tag::AUDIO,
                Tag::VIDEO,
                Tag::SELECT,
                Tag::OPTION,
                Tag::OPTGROUP,
                Tag::TEXTAREA,
                Tag::KEYGEN,
                Tag::ISINDEX,
                Tag::PROGRESS,
                Tag::METER,
            ],
        ),
        (
            Kind::Block,
            &[
                Tag::HTML,
                Tag::BODY,
                Tag::P,
                Tag::DIV,
                Tag::SECTION,
                Tag::ARTICLE,
                Tag::ASIDE,
                Tag::NAV,
                Tag::HEADER,
                Tag::FOOTER,
                Tag::MAIN,
                Tag::ADDRESS,
                Tag::FIGURE,
                Tag::FIGCAPTION,
                Tag::FORM,
                Tag::FIELDSET,
                Tag::LEGEND,
                Tag::DETAILS,
                Tag::SUMMARY,
                Tag::DIALOG,
                Tag::DL,
                Tag::HGROUP,
                Tag::SEARCH,
                Tag::CENTER,
                Tag::MARQUEE,
                Tag::MULTICOL,
            ],
        ),
        (
            Kind::Heading,
            &[Tag::H1, Tag::H2, Tag::H3, Tag::H4, Tag::H5, Tag::H6],
        ),
        (Kind::Strong, &[Tag::STRONG, Tag::B]),
        (Kind::Em, &[Tag::EM, Tag::I, Tag::CITE, Tag::DFN, Tag::VAR]),
        (Kind::Del, &[Tag::DEL, Tag::S, Tag::STRIKE]),
        (Kind::Sub, &[Tag::SUB]),
        (Kind::Sup, &[Tag::SUP]),
        (Kind::Quote, &[Tag::Q]),
        (Kind::Link, &[Tag::A]),
        (Kind::Image, &[Tag::IMG]),
        (Kind::Code, &[Tag::CODE, Tag::KBD, Tag::SAMP, Tag::TT]),
        (
            Kind::Pre,
            &[Tag::PRE, Tag::LISTING, Tag::XMP, Tag::PLAINTEXT],
        ),
        (Kind::Br, &[Tag::BR]),
        (Kind::Hr, &[Tag::HR]),
        (Kind::List, &[Tag::UL, Tag::MENU, Tag::DIR]),
        (Kind::OrderedList, &[Tag::OL]),
        (Kind::ListItem, &[Tag::LI]),
        (Kind::Blockquote, &[Tag::BLOCKQUOTE]),
        (Kind::Term, &[Tag::DT]),
        (Kind::Definition, &[Tag::DD]),
        (Kind::Table, &[Tag::TABLE]),
        (Kind::TableRow, &[Tag::TR]),
    ];
    const MORE: [(Kind, &[Tag]); 4] = [
        (Kind::TableCell, &[Tag::TD, Tag::TH]),
        (Kind::TablePart, &[Tag::THEAD, Tag::TBODY, Tag::TFOOT]),
        (Kind::Caption, &[Tag::CAPTION]),
        (Kind::Input, &[Tag::INPUT]),
    ];

    let mut kinds = [Kind::Inline; TAG_COUNT];
    let mut g = 0;
    while g < GROUPS.len() + MORE.len() {
        let (kind, tags) = if g < GROUPS.len() {
            GROUPS[g]
        } else {
            MORE[g - GROUPS.len()]
        };
        let mut t = 0;
        while t < tags.len() {
            kinds[tags[t].0 as usize] = kind;
            t += 1;
        }
        g += 1;
    }
    kinds
}

// ----- chars, as .NET sees them -----

pub(crate) fn in_table(table: &[(u16, u16)], c: char) -> bool {
    let c = c as u32;
    if c > 0xFFFF {
        return false;
    }
    let c = c as u16;
    table
        .binary_search_by(|&(lo, hi)| {
            if hi < c {
                std::cmp::Ordering::Less
            } else if lo > c {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

/// char.IsPunctuation || char.IsSymbol; false outside the BMP (a surrogate is neither).
#[inline]
fn is_punctuation_or_symbol(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_punctuation();
    }
    in_table(&PUNCTUATION_OR_SYMBOL, c)
}

/// A punctuation char for the rules of emphasis: Unicode punctuation and symbols, and what is outside the BMP
/// (char.IsSurrogate: an emoji is one).
#[inline]
fn is_punctuation(c: char) -> bool {
    c as u32 > 0xFFFF || is_punctuation_or_symbol(c)
}

/// char.IsLetterOrDigit; false outside the BMP.
#[inline]
fn is_letter_or_digit(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphanumeric();
    }
    in_table(&LETTER_OR_DIGIT, c)
}

/// c <= ' ' || char.IsWhiteSpace(c)
#[inline]
fn is_space(c: char) -> bool {
    c <= ' ' || (!c.is_ascii() && c.is_whitespace())
}

/// The char at byte i of s; '\0' at the end.
#[inline]
fn char_at(s: &str, i: usize) -> char {
    match s.as_bytes().get(i) {
        None => '\0',
        Some(&b) if b < 0x80 => b as char,
        Some(_) => s[i..].chars().next().unwrap_or('\0'),
    }
}

/// The char that starts at byte i of s and its length.
#[inline]
fn char_len_at(s: &str, i: usize) -> (char, usize) {
    let b = s.as_bytes()[i];
    if b < 0x80 {
        return (b as char, 1);
    }
    let c = s[i..].chars().next().unwrap_or('\u{FFFD}');
    (c, c.len_utf8())
}

/// A character reference decoded.
enum Reference {
    Char(char),
    Str(&'static str),
}

impl Reference {
    fn first(&self) -> char {
        match self {
            Reference::Char(c) => *c,
            Reference::Str(s) => s.chars().next().unwrap_or('\0'),
        }
    }

    /// What comes after the first char.
    fn rest(&self) -> &'static str {
        match self {
            Reference::Char(_) => "",
            Reference::Str(s) => {
                let first = s.chars().next().map_or(0, char::len_utf8);
                &s[first..]
            }
        }
    }
}

/// The reference that the text after a '&' starts with (as in text, not in an attribute): the bytes it takes
/// after the '&', and its value.
fn reference(after_amp: &[u8]) -> Option<(usize, Reference)> {
    if after_amp.first() == Some(&b'#') {
        match_numeric(after_amp).map(|(n, c)| (n, Reference::Char(c)))
    } else {
        match_named(after_amp, false).map(|(n, s)| (n, Reference::Str(s)))
    }
}

// ----- the converter -----

#[derive(Clone, Copy)]
struct Frame {
    end: usize,       // the last byte of the element
    inner_end: usize, // the last byte of its content
    kind: Kind,
    a: i32, // what its kind needs: a list its next number (-1: bullets), a list item whether it has a prefix,
    b: i32, // a cell its colspan and rowspan, a list the list around it
    c: i32, // a list whether it has the other marker
}

const MAX_LIST_NUMBER: i32 = 999_999_999; // CommonMark: at most nine digits

// What separates the next content from what is written, in rising order.
const NONE: u8 = 0;
const HARD: u8 = 1; // <br>: a line break inside a paragraph
const LINE: u8 = 2; // the next line: a list item, a table row
const BLANK: u8 = 3; // a blank line: the next block

// Deeper lists and quotes are not indented any more: every line of a page starts with at most this much,
// whatever the page nests (32 lists numbered from 999,999,999 would put 352 chars before every line).
const MAX_PREFIX_DEPTH: usize = 32;
const MAX_PREFIX_WIDTH: i32 = 64;

const MARKER_BULLET: i32 = 1;
const MARKER_DEFINITION: i32 = 2;
const MARKER_NUMBER: i32 = 3; // + the number

#[derive(Clone, Copy, Default)]
struct Prefix {
    width: i32,  // of a list item: its indent; 0: a quote, "> "
    marker: i32, // the marker that takes the place of the indent on the first line; 0 when it is written
    other: bool, // "*" and "1)" in place of "-" and "1.": the list comes right after another one of its kind
}

#[derive(Clone, Copy)]
struct Wrapper {
    kind: Kind,
    opened: bool, // its start is written
}

// What makes "**" before or after it count as emphasis where the text alone would not; nothing of it is shown.
const EMPTY_COMMENT: &str = "<!---->";

/// What the address of a link is put after: see `resolve_url`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum UrlPrefix {
    None,
    Site,
    Folder,
}

#[derive(Clone, Copy, Default)]
struct TableState {
    end: usize,     // the last byte of the table
    columns: i32,   // of its widest row
    rows: i32,      // rows written
    column: i32,    // in the open row: where the next cell goes
    row_end: usize, // the last byte of the open row
    row_open: bool,
    header_row: bool, // the first row is the heading row
    spans: bool,      // a cell has a colspan or a rowspan
}

#[derive(Default)]
struct TableScan {
    rows: i32,
    columns: i32,
    cells: i32,
    column: i32,
    row_end: usize,
    row_cells: i32,
    row_open: bool,
    row_in_head: bool,
    row_all_headings: bool,
    header_row: bool,
    blocks: bool,
    spans: bool,
}

struct Converter<'a> {
    // the page
    doc: &'a Document,
    nodes: &'a [NodeData],
    src: &'a str,
    links: bool,
    images: bool,
    page_read: bool,
    page_site: Option<String>, // "https://example.com": what a link that starts with "/" is put after
    page_folder: Option<String>, // "https://example.com/dir/": the same for a link that starts with a name

    // the result, and text taken out of markup on its way there (a piece of text, the content of <code> or <pre>)
    buf: Vec<u8>,
    scratch: String,

    // the open elements
    frames: Vec<Frame>,
    list_frame: i32,        // the innermost open list, or -1
    last_list_end: isize, // the length of the result when the last list ended: nothing is written since if it is the same
    last_list_depth: usize, // the prefixes around that list
    last_list_ordered: bool,
    last_list_other: bool, // it had the other marker

    // what is written before the next content
    brk: u8,
    break_depth: usize, // how many of the prefixes the blank line keeps: those of the outermost block that asked for it
    pending_space: bool, // whitespace seen: one space before the next text
    line_empty: bool, // nothing is written on the line (in the table cell) yet: no space goes there
    block_start: bool, // the next char is where Markdown looks for "#", "-", "1." and the like
    heading_pending: i32, // the level of a heading whose "## " is not written yet
    heading_start: usize, // where the text of the heading starts in the result
    in_heading: bool,

    // the prefixes of the lines: lists and quotes
    prefixes: [Prefix; MAX_PREFIX_DEPTH],
    prefix_count: usize,
    prefix_width: i32,       // the chars they put before every line
    marker_pending: i32,     // markers not written yet
    cell_prefix_base: usize, // the prefixes from here on are of lists inside the open table cell

    // The open inline pairs, outermost first. A pair starts with the first content inside it and ends with its
    // element, or before a block ends (then it starts again with the next content): the written ones are always
    // the outer ones.
    wraps: [Wrapper; 8],
    wrap_count: usize,
    wraps_opened: i32,
    wraps_to_open: i32,
    active: u32,                // a bit per kind: <b><b>x</b></b> is one pair
    last_close: Kind, // the "**", "*" or "~~" written last, to join it with the same one starting right after
    last_close_position: usize, // where it starts in the result
    link_depth: i32,  // inside the text of a link or of an image: brackets are escaped
    bracket: isize,   // where the last plain ']' is in the result
    close_risk: bool, // the "**", "*" or "~~" written last comes after a punctuation char, see begin_content_slow
    close_position: usize, // where that marker ends in the result
    close_marker: u8, // its char
    link_url: Cow<'a, str>, // of the open link
    link_prefix: UrlPrefix, // what its address is put after
    title_start: usize, // its title in the source
    title_len: usize,

    // One table at a time: a table with a table inside is not written as a table.
    table: TableState,
    in_table: bool,
    gap: bool,         // in a table, outside its cells: nothing there is text of the table
    cell_depth: i32,   // 1 inside a cell
    covered: Vec<i32>, // per column, the rows below the current one that a cell with a rowspan covers

    // The cells that may still be written without content, to make the rows of a table even. A row of 1000 columns
    // (colspan="1000") above 50,000 short rows would otherwise make megabytes of "|  |" out of a small page.
    pad_budget: i64,
}

impl<'a> Converter<'a> {
    /// `length`: of the part of the page to convert, in UTF-16 chars as .NET counts it.
    fn new(doc: &'a Document, options: MarkdownOptions, length: usize) -> Converter<'a> {
        Converter {
            doc,
            nodes: &doc.nodes,
            src: &doc.source,
            links: options.links,
            images: options.images,
            page_read: false,
            page_site: None,
            page_folder: None,
            buf: Vec::with_capacity((length / 2).max(256)),
            scratch: String::new(),
            frames: Vec::with_capacity(32),
            list_frame: -1,
            last_list_end: -1,
            last_list_depth: 0,
            last_list_ordered: false,
            last_list_other: false,
            brk: NONE,
            break_depth: usize::MAX,
            pending_space: false,
            line_empty: true,
            block_start: true,
            heading_pending: 0,
            heading_start: 0,
            in_heading: false,
            prefixes: [Prefix::default(); MAX_PREFIX_DEPTH],
            prefix_count: 0,
            prefix_width: 0,
            marker_pending: 0,
            cell_prefix_base: 0,
            wraps: [Wrapper {
                kind: Kind::Inline,
                opened: false,
            }; 8],
            wrap_count: 0,
            wraps_opened: 0,
            wraps_to_open: 0,
            active: 0,
            last_close: Kind::Inline,
            last_close_position: 0,
            link_depth: 0,
            bracket: -2,
            close_risk: false,
            close_position: 0,
            close_marker: 0,
            link_url: Cow::Borrowed(""),
            link_prefix: UrlPrefix::None,
            title_start: 0,
            title_len: 0,
            table: TableState::default(),
            in_table: false,
            gap: false,
            cell_depth: 0,
            covered: Vec::new(),
            // cells written only to make the rows of a table even, see scan_table
            pad_budget: 4 * length as i64 + 4096,
        }
    }

    fn push(&mut self, node: &NodeData, kind: Kind, a: i32, b: i32, c: i32) {
        self.frames.push(Frame {
            end: node.end as usize,
            inner_end: node.inner_end as usize,
            kind,
            a,
            b,
            c,
        });
    }

    fn run(&mut self, first: usize, root: Option<usize>, start: usize, end: usize) {
        let nodes = self.nodes;
        let count = nodes.len();
        let mut pos = start; // the source is written up to here

        let mut i = first;
        while i < count {
            let node = &nodes[i];
            let tag_start = node.start as usize;
            if tag_start > end {
                break;
            }

            while self.frames.last().is_some_and(|f| f.end < tag_start) {
                pos = self.close_frame(pos);
            }
            self.text(pos, tag_start);

            // a tag without an end (<br>, <img>, a comment) has no content
            let container = node.inner_start > 0 && node.inner_end > 0;
            pos = if container {
                node.inner_start as usize
            } else {
                node.end as usize + 1
            };

            // a custom tag: only its content counts
            let kind = if node.key >= 0 {
                KINDS[node.key as usize]
            } else {
                Kind::Inline
            };
            if kind != Kind::Inline {
                if self.in_table
                    && self.table.row_open
                    && self.cell_depth == 0
                    && tag_start > self.table.row_end
                {
                    self.end_row();
                }

                if self.open_tag(i, node, kind, container, root == Some(i)) {
                    // written as a whole, or left out: the tags inside it are passed over
                    let node_end = node.end;
                    pos = node_end as usize + 1;
                    while i + 1 < count && nodes[i + 1].start <= node_end {
                        i += 1;
                    }
                }
            }
            i += 1;
        }

        while !self.frames.is_empty() {
            pos = self.close_frame(pos);
        }
        self.text(pos, end + 1);
    }

    /// Returns true when the element is done with: its content is not to be read as tags and text.
    fn open_tag(
        &mut self,
        index: usize,
        node: &NodeData,
        kind: Kind,
        container: bool,
        is_root: bool,
    ) -> bool {
        if self.gap {
            // Between the cells of a table only the parts of the table count, and what is wrapped around them (<b>, <a>).
            match kind {
                Kind::Table
                | Kind::TableRow
                | Kind::TableCell
                | Kind::TablePart
                | Kind::Caption
                | Kind::Strong
                | Kind::Em
                | Kind::Del
                | Kind::Sub
                | Kind::Sup
                | Kind::Quote
                | Kind::Link => {}
                Kind::Skip | Kind::Code | Kind::Pre => return true,
                _ => return false,
            }
        }

        match kind {
            Kind::Skip => !is_root, // asked for directly (title.markdown()), it still gives its text

            Kind::Block => {
                self.brk(BLANK);
                if container {
                    self.push(node, Kind::Block, 0, 0, 0);
                }
                false
            }

            Kind::Heading => {
                self.brk(BLANK);
                if !container {
                    return false;
                }
                if self.in_heading || self.cell_depth > 0 {
                    self.push(node, Kind::Block, 0, 0, 0);
                    return false;
                }
                self.in_heading = true;
                self.heading_pending = node.key as i32 - Tag::H1.0 as i32 + 1;
                self.push(node, Kind::Heading, 0, 0, 0);
                false
            }

            Kind::Strong | Kind::Em | Kind::Del | Kind::Sub | Kind::Sup | Kind::Quote => {
                if container && self.activate(kind) {
                    self.push(node, kind, 0, 0, 0);
                }
                false
            }

            Kind::Link => {
                // a link inside a link is its text
                if container
                    && self.links
                    && self.active & bit(Kind::Link) == 0
                    && self.read_link(index)
                    && self.activate(Kind::Link)
                {
                    self.push(node, Kind::Link, 0, 0, 0);
                }
                false
            }

            Kind::Image => {
                if self.images {
                    self.write_image(index);
                }
                false
            }

            Kind::Code => {
                if !container {
                    return false;
                }
                self.write_code(node);
                true
            }

            Kind::Pre => {
                if !container {
                    return false;
                }
                if self.in_heading || self.cell_depth > 0 {
                    // one line there: a code span, set apart as a block is
                    self.brk(BLANK);
                    self.write_code(node);
                    self.brk(BLANK);
                } else {
                    self.write_pre(index, node);
                }
                true
            }

            Kind::Br => {
                self.brk(HARD);
                false
            }

            Kind::Hr => {
                self.brk(BLANK);
                if self.in_heading || self.cell_depth > 0 {
                    return false; // no rule in one line: what it separates is set apart
                }
                self.start_line();
                self.write_str("---");
                self.line_empty = false;
                self.block_start = false;
                self.brk(BLANK);
                false
            }

            Kind::List | Kind::OrderedList => {
                // a list in a list item follows its text on the next line; any other list is a block of its own
                let in_item =
                    self.prefix_count > 0 && self.prefixes[self.prefix_count - 1].width != 0;
                self.brk(if in_item { LINE } else { BLANK });
                if !container {
                    return false;
                }

                // Two lists of one kind with nothing between them would be read as one list:
                // the second one gets the other marker ("*" for "-", "1)" for "1.").
                let ordered = kind == Kind::OrderedList;
                let other = self.last_list_end == self.buf.len() as isize
                    && self.last_list_ordered == ordered
                    && self.last_list_depth == self.prefix_count
                    && !self.last_list_other;

                let start = if ordered { self.read_start(index) } else { -1 };
                self.push(node, Kind::List, start, self.list_frame, i32::from(other));
                self.list_frame = self.frames.len() as i32 - 1;
                false
            }

            Kind::ListItem => {
                self.brk(LINE);
                self.last_list_end = -1;
                if !container {
                    return false;
                }

                let (mut marker, mut width, mut other) = (MARKER_BULLET, 2, false);
                if self.list_frame >= 0 {
                    let list = &mut self.frames[self.list_frame as usize];
                    other = list.c != 0;
                    if list.a >= 0 {
                        marker = MARKER_NUMBER + list.a;
                        width = digits(list.a) + 2;
                        if list.a < MAX_LIST_NUMBER {
                            list.a += 1;
                        }
                    }
                }

                if !self.can_indent(width) {
                    self.push(node, Kind::ListItem, 0, 0, 0);
                    return false;
                }

                self.push_prefix(width, marker, other);
                self.push(node, Kind::ListItem, 1, 0, 0);
                false
            }

            Kind::Blockquote => {
                self.brk(BLANK);
                if !container {
                    return false;
                }
                if !self.can_indent(2) || self.in_heading || self.cell_depth > 0 {
                    self.push(node, Kind::Block, 0, 0, 0);
                    return false;
                }
                self.push_prefix(0, 0, false);
                self.push(node, Kind::Blockquote, 0, 0, 0);
                false
            }

            Kind::Term => {
                self.brk(BLANK);
                if container {
                    self.push(node, Kind::Term, 0, 0, 0);
                }
                false
            }

            Kind::Definition => {
                self.brk(LINE);
                if !container {
                    return false;
                }
                if !self.can_indent(2) {
                    self.push(node, Kind::ListItem, 0, 0, 0);
                    return false;
                }
                self.push_prefix(2, MARKER_DEFINITION, false);
                self.push(node, Kind::ListItem, 1, 0, 0);
                false
            }

            Kind::Input => {
                self.write_checkbox(index);
                false
            }

            Kind::Table => {
                self.open_table(index, node, container);
                false
            }

            Kind::TableRow => {
                self.open_row(node, container);
                false
            }

            Kind::TableCell => {
                self.open_cell(index, node, container);
                false
            }

            Kind::Caption => self.open_caption(node, container),

            _ => false, // thead, tbody, tfoot
        }
    }

    /// Ends the innermost open element; returns the position after it.
    fn close_frame(&mut self, pos: usize) -> usize {
        let frame = self.frames.pop().expect("an open element");
        self.text(pos, frame.inner_end + 1);

        match frame.kind {
            Kind::Block => self.brk(BLANK),

            Kind::Heading => {
                let written = self.heading_pending == 0;
                self.in_heading = false;
                self.heading_pending = 0;
                self.pending_space = false;
                self.brk(BLANK);
                if written {
                    self.escape_heading_end();
                }
            }

            Kind::Strong
            | Kind::Em
            | Kind::Del
            | Kind::Sub
            | Kind::Sup
            | Kind::Quote
            | Kind::Link => self.deactivate(frame.kind),

            Kind::List => {
                self.list_frame = frame.b;
                self.last_list_end = self.buf.len() as isize;
                self.last_list_ordered = frame.a >= 0;
                self.last_list_other = frame.c != 0;
                self.last_list_depth = self.prefix_count;
                self.brk(BLANK);
            }

            Kind::ListItem => {
                // A blank line asked for at the end of an item (</p></li>, </ul></li>) is not one between the items.
                if frame.a != 0 && self.pop_prefix() && self.brk > LINE {
                    self.brk = LINE;
                }
                self.last_list_end = -1; // a list in the next item is not a neighbour of the one that ended in this item
                self.brk(LINE);
            }

            Kind::Blockquote => {
                self.pop_prefix();
                self.brk(BLANK);
            }

            Kind::Term => self.brk(LINE),

            Kind::Table => self.close_table(),

            Kind::TableCell => self.close_cell(frame.a, frame.b),

            Kind::Caption => {
                self.brk(BLANK);
                self.gap = true;
            }

            _ => {}
        }

        frame.end + 1
    }

    // ----- text -----

    /// Writes the source text `[from, to)`: what is between two tags.
    fn text(&mut self, from: usize, to: usize) {
        if to <= from || self.gap {
            return;
        }

        let text = slice(self.src, from, to);
        if memchr::memchr2(b'<', b'&', text.as_bytes()).is_some() {
            let mut scratch = take(&mut self.scratch);
            scratch.clear();
            clean(text, &mut scratch);
            self.write_text(&scratch);
            self.scratch = scratch;
        } else {
            self.write_text(text);
        }
    }

    // ----- attributes -----

    fn scanner(&self, index: usize) -> AttrScanner<'a> {
        AttrScanner::new(Node {
            doc: self.doc,
            index: index as u32,
        })
    }

    /// The value of the first attribute with that name as written, or "".
    fn attribute(&self, index: usize, name: &str) -> &'a str {
        let mut scanner = self.scanner(index);
        while let Some(a) = scanner.next_attr() {
            if scanner.name(&a).eq_ignore_ascii_case(name) {
                return scanner.value(&a);
            }
        }
        ""
    }

    /// The number an ordered list starts with.
    fn read_start(&self, index: usize) -> i32 {
        let value = self.attribute(index, "start").trim();
        if value.is_empty() || value.len() > 9 {
            return 1;
        }

        let mut start = 0;
        for c in value.bytes() {
            if !c.is_ascii_digit() {
                return 1;
            }
            start = start * 10 + (c - b'0') as i32;
        }
        start
    }

    // ----- links and images -----

    /// Reads href and title of an <a>; false when it is not a link to write (no address, a script).
    fn read_link(&mut self, index: usize) -> bool {
        let mut href = "";
        let (mut has_href, mut has_title) = (false, false);
        let (mut title_start, mut title_len) = (0, 0);

        let mut scanner = self.scanner(index);
        while let Some(a) = scanner.next_attr() {
            let name = scanner.name(&a);
            if name.len() == 4 {
                if has_href || !name.eq_ignore_ascii_case("href") {
                    continue;
                }
                has_href = true;
                href = scanner.value(&a);
            } else if name.len() == 5 {
                if has_title || !name.eq_ignore_ascii_case("title") {
                    continue;
                }
                has_title = true;
                if let Some(start) = a.value_start {
                    title_start = start;
                    title_len = a.value_len;
                }
            }
        }

        if !has_href {
            return false;
        }

        let (url, prefix) = self.resolve_url(href);
        if !is_usable_url(&url) {
            return false;
        }

        self.link_url = url;
        self.link_prefix = prefix;
        self.title_start = title_start;
        self.title_len = title_len;
        true
    }

    /// The address as [`Node::href`] gives it: character references decoded and, when the page has a URL, made
    /// absolute: the prefix, if there is one, followed by what is returned. "" for an empty address and for "#".
    fn resolve_url(&mut self, raw: &'a str) -> (Cow<'a, str>, UrlPrefix) {
        let raw = raw.trim();
        if raw.is_empty() || raw == "#" {
            return (Cow::Borrowed(""), UrlPrefix::None);
        }

        let needs_decode = needs_decoding(raw);
        if !needs_decode && (starts_with_fold(raw, "http://") || starts_with_fold(raw, "https://"))
        {
            return (Cow::Borrowed(raw), UrlPrefix::None); // already what it would be resolved to
        }

        if !self.page_read {
            self.read_page();
        }
        let Some(base) = self.doc.base.as_ref() else {
            return (
                if needs_decode {
                    decode(raw, true)
                } else {
                    Cow::Borrowed(raw)
                },
                UrlPrefix::None,
            );
        };

        // Most links of a page are plain paths ("/catalogue/page-2.html", "item.html?id=5"): resolved, they are
        // the address of the site or of the folder of the page followed by the link as it is written.
        // Nothing is made for them; any other link is resolved as Node::href resolves it.
        if !needs_decode && is_plain_path(raw) {
            let (prefix, kind) = if raw.starts_with('/') {
                (&self.page_site, UrlPrefix::Site)
            } else {
                (&self.page_folder, UrlPrefix::Folder)
            };
            if prefix.is_some() {
                return (Cow::Borrowed(raw), kind);
            }
        }

        (
            Cow::Owned(correct_link(raw, &self.doc.url, Some(base))),
            UrlPrefix::None,
        )
    }

    /// The addresses of the site and of the folder of the page, as a link that starts with "/" or with a name is
    /// resolved against it.
    fn read_page(&mut self) {
        self.page_read = true;
        let doc = self.doc;
        let Some(base) = doc.base.as_ref() else {
            return;
        };
        let url = doc.url.as_str();
        let prefix = |link: &str| -> Option<String> {
            let resolved = correct_link(link, url, Some(base));
            resolved.strip_suffix(link).map(|p| p.to_string())
        };
        self.page_site = prefix("/x");
        self.page_folder = prefix("x");
    }

    fn write_image(&mut self, index: usize) {
        let (mut src, mut lazy, mut alt, mut title) = ("", "", "", "");
        let mut lazy_rank = 0;

        let mut scanner = self.scanner(index);
        while let Some(a) = scanner.next_attr() {
            if a.value_start.is_none() || a.value_len == 0 {
                continue;
            }

            let name = scanner.name(&a);
            let value = scanner.value(&a);
            match name.len() {
                3 => {
                    if src.is_empty() && name.eq_ignore_ascii_case("src") {
                        src = value;
                    } else if alt.is_empty() && name.eq_ignore_ascii_case("alt") {
                        alt = value;
                    }
                }
                5 => {
                    if title.is_empty() && name.eq_ignore_ascii_case("title") {
                        title = value;
                    }
                }
                // Images loaded by a script when they scroll into view: the real address is in one of these,
                // and src, if there is one, is a placeholder.
                8 => {
                    if lazy_rank < 3 && name.eq_ignore_ascii_case("data-src") {
                        lazy = value;
                        lazy_rank = 3;
                    }
                }
                13 => {
                    if lazy_rank < 2 && name.eq_ignore_ascii_case("data-lazy-src") {
                        lazy = value;
                        lazy_rank = 2;
                    } else if lazy_rank < 1 && name.eq_ignore_ascii_case("data-original") {
                        lazy = value;
                        lazy_rank = 1;
                    }
                }
                _ => {}
            }
        }

        let (mut url, mut prefix) = self.resolve_url(lazy);
        if !is_usable_url(&url) {
            (url, prefix) = self.resolve_url(src);
            if !is_usable_url(&url) {
                return;
            }
        }

        self.begin_content('!');
        self.write_str("![");
        self.line_empty = false;
        self.block_start = false;

        let text = decode(alt, true);
        let text = text.trim();
        if !text.is_empty() {
            self.link_depth += 1;
            self.write_text(text);
            self.link_depth -= 1;
            self.pending_space = false;
        }

        self.write_str("](");
        write_url(
            &mut self.buf,
            prefix_of(prefix, &self.page_site, &self.page_folder),
            &url,
        );
        if !title.is_empty() {
            self.write_title(title);
        }
        self.buf.push(b')');
    }

    /// A checkbox that starts a list item makes it a task: `- [x] done`.
    fn write_checkbox(&mut self, index: usize) {
        if self.prefix_count == 0
            || matches!(
                self.prefixes[self.prefix_count - 1].marker,
                0 | MARKER_DEFINITION
            )
        {
            return;
        }

        let (mut is_checkbox, mut is_checked) = (false, false);
        let mut scanner = self.scanner(index);
        while let Some(a) = scanner.next_attr() {
            let name = scanner.name(&a);
            if name.len() == 4 && a.value_start.is_some() && name.eq_ignore_ascii_case("type") {
                is_checkbox = scanner.value(&a).trim().eq_ignore_ascii_case("checkbox");
            } else if name.len() == 7 && name.eq_ignore_ascii_case("checked") {
                is_checked = true;
            }
        }

        if !is_checkbox {
            return;
        }

        self.begin_content('['); // the marker of the item
        self.write_str(if is_checked { "[x]" } else { "[ ]" });
        self.line_empty = false;
        self.block_start = false;
        self.pending_space = true;
    }

    // ----- code -----

    /// <code>, <kbd>, <samp>, <tt>: a code span.
    fn write_code(&mut self, node: &NodeData) {
        let mut code = take(&mut self.scratch);
        code.clear();
        collect_text(self.inner(node), false, false, &mut code);
        if !code.is_empty() {
            self.write_code_span(&code);
        }
        self.scratch = code;
    }

    fn write_code_span(&mut self, code: &str) {
        // the fence is one backtick longer than the longest run of them in the code
        let fence = longest_run(code, b'`') + 1;
        let pad = code.starts_with('`') || code.ends_with('`');

        self.begin_content('`');
        self.write_repeat(b'`', fence);
        if pad {
            self.buf.push(b' ');
        }

        if self.cell_depth > 0 && code.contains('|') {
            // a table is split into cells before its code spans are read
            for &c in code.as_bytes() {
                if c == b'|' {
                    self.buf.push(b'\\');
                }
                self.buf.push(c);
            }
        } else {
            self.write_str(code);
        }

        if pad {
            self.buf.push(b' ');
        }
        self.write_repeat(b'`', fence);
        self.line_empty = false;
        self.block_start = false;
    }

    /// The content of an element in the source.
    fn inner(&self, node: &NodeData) -> &'a str {
        slice(
            self.src,
            node.inner_start as usize,
            node.inner_end as usize + 1,
        )
    }

    /// <pre>: a fenced code block, with the language of `class="language-…"`.
    fn write_pre(&mut self, index: usize, node: &NodeData) {
        // the content of <xmp> is text as written, with its tags and character references
        let raw = node.key >= 0 && raw_text_end(node.key as usize).is_some();
        let mut text = take(&mut self.scratch);
        text.clear();
        collect_text(self.inner(node), true, raw, &mut text);

        // a line break right after <pre> is not part of its text
        let mut code = text.as_str();
        if let Some(rest) = code.strip_prefix('\n') {
            code = rest;
        }
        let code = code.trim_end();
        if !code.is_empty() {
            let language = self.read_language(index, node);

            self.brk(BLANK);
            self.start_line();

            let fence = (longest_run(code, b'`') + 1).max(3);
            self.write_repeat(b'`', fence);
            self.write_str(language);

            for line in code.split('\n') {
                self.new_line(line.is_empty());
                self.write_str(line);
            }

            self.new_line(false);
            self.write_repeat(b'`', fence);
            self.line_empty = false;
            self.block_start = false;
            self.brk(BLANK);
        }
        self.scratch = text;
    }

    /// The language of a code block: `class="language-x"` or `lang-x` on the <pre> or on its <code>.
    fn read_language(&self, index: usize, node: &NodeData) -> &'a str {
        let language = language_of(self.attribute(index, "class"));
        if !language.is_empty() || index + 1 >= self.nodes.len() {
            return language;
        }

        let child = &self.nodes[index + 1];
        if child.start < node.end && child.key == Tag::CODE.0 as i16 {
            language_of(self.attribute(index + 1, "class"))
        } else {
            ""
        }
    }

    // ----- writing -----

    #[inline]
    fn write_str(&mut self, s: &str) {
        self.buf.extend_from_slice(s.as_bytes());
    }

    #[inline]
    fn write_repeat(&mut self, c: u8, count: usize) {
        self.buf.resize(self.buf.len() + count, c);
    }

    /// The last char written (as .NET sees it: outside the BMP a surrogate, which is neither a letter nor a space).
    fn last_char(&self) -> char {
        match self.buf.last() {
            None => '\n',
            Some(&b) if b < 0x80 => b as char,
            Some(_) => {
                let mut start = self.buf.len() - 1;
                while start > 0 && self.buf[start] & 0xC0 == 0x80 {
                    start -= 1;
                }
                std::str::from_utf8(&self.buf[start..])
                    .ok()
                    .and_then(|s| s.chars().next())
                    .unwrap_or('\u{FFFD}')
            }
        }
    }

    // ----- breaks -----

    /// Asks for a break before the next content. Nothing is written until that content comes.
    fn brk(&mut self, mut level: u8) {
        // Not between the cells of a table, and not before the first content of a list item: "- " and its text are one line.
        if self.gap || self.marker_pending > 0 {
            return;
        }

        if self.in_heading {
            // a heading is one line
            if self.heading_pending == 0 {
                self.pending_space = true;
            }
            return;
        }

        // "**" and "[…](…)" do not reach over blocks: they end here and start again with the next text
        if level >= LINE && self.wraps_opened > 0 {
            self.close_wrappers();
        }

        // <br><br> is a paragraph; where a block starts or ends anyway, a <br> adds nothing
        if level == HARD && self.brk != NONE {
            level = if self.brk == HARD { BLANK } else { self.brk };
        }

        if level > self.brk {
            self.brk = level;
        }
        if self.prefix_count < self.break_depth {
            self.break_depth = self.prefix_count;
        }
        self.pending_space = false;
    }

    #[inline]
    fn pending(&self) -> bool {
        self.brk != NONE
            || self.marker_pending != 0
            || self.heading_pending != 0
            || self.wraps_to_open != 0
            || self.close_risk
    }

    /// Before any content that is not text; `next` is its first char.
    #[inline]
    fn begin_content(&mut self, next: char) {
        if self.pending() || self.pending_space {
            self.begin_content_slow(next);
        }
    }

    /// Writes what was put off until some content comes: the break, the prefixes, a space, the inline pairs.
    /// `next` is the first char of that content.
    #[inline(never)]
    fn begin_content_slow(&mut self, next: char) {
        if self.brk != NONE || self.marker_pending != 0 || self.heading_pending != 0 {
            self.flush_block_start();
        } else if self.pending_space {
            if !self.line_empty {
                self.buf.push(b' ');
            }
            self.pending_space = false;
        }

        if self.close_risk {
            // "**" after a punctuation char ends the emphasis only before whitespace or punctuation ("right-flanking"):
            // in "**Note:**text" it would stay two asterisks. An empty comment after it is such punctuation.
            if self.close_position == self.buf.len() && !is_space(next) && !is_punctuation(next) {
                self.write_str(EMPTY_COMMENT);
            }
            self.close_risk = false;
        }

        if self.wraps_to_open != 0 {
            self.open_wrappers(next);
        }
    }

    /// The same for what is not inline: a rule, a code block, a table row.
    fn start_line(&mut self) {
        if self.brk != NONE || self.marker_pending != 0 || self.heading_pending != 0 {
            self.flush_block_start();
        }
        self.pending_space = false;
    }

    fn flush_block_start(&mut self) {
        let level = self.brk;
        self.brk = NONE;
        self.pending_space = false;

        if self.cell_depth > 0 {
            // A table cell is one line: a break in it is <br>, and of a list only the markers are left.
            if level != NONE && !self.line_empty {
                self.write_str("<br>");
            }
            self.write_markers(self.cell_prefix_base);
            self.line_empty = true;
            self.break_depth = usize::MAX;
            return;
        }

        if !self.buf.is_empty() {
            match level {
                HARD => self.write_str("  \n"),
                LINE => self.buf.push(b'\n'),
                BLANK => {
                    self.buf.push(b'\n');
                    self.write_blank_line();
                    self.buf.push(b'\n');
                }
                _ => {}
            }
        }

        if self.buf.is_empty() || level != NONE {
            self.write_prefix();
            self.line_empty = true;
            self.block_start = true;
        } else {
            self.write_markers(0); // no new line (a list in a heading)
        }

        if self.heading_pending != 0 {
            self.write_repeat(b'#', self.heading_pending as usize);
            self.buf.push(b' ');
            self.heading_pending = 0;
            self.heading_start = self.buf.len();
            self.block_start = false;
        }

        self.break_depth = usize::MAX;
    }

    /// A line break inside a block that is written as a whole (a code block, a table).
    fn new_line(&mut self, blank: bool) {
        self.buf.push(b'\n');
        let start = self.buf.len();
        self.write_prefix();
        if blank {
            while self.buf.len() > start && self.buf.last() == Some(&b' ') {
                self.buf.pop();
            }
        }
    }

    /// "## C #" would lose its "#": a run of '#' at the end, after a space, closes the heading.
    fn escape_heading_end(&mut self) {
        let start = self.heading_start;
        if self.buf.len() <= start || self.buf.last() != Some(&b'#') {
            return;
        }

        let mut run = self.buf.len() - 1;
        while run > start && self.buf[run - 1] == b'#' {
            run -= 1;
        }
        if run > start && self.buf[run - 1] != b' ' {
            return;
        }

        self.buf.insert(run, b'\\');
    }

    // ----- prefixes: what every line of a list item or of a quote starts with -----

    /// Whether one more prefix of that width (2 for a quote) may be put before the lines.
    fn can_indent(&self, width: i32) -> bool {
        self.prefix_count < MAX_PREFIX_DEPTH && self.prefix_width + width <= MAX_PREFIX_WIDTH
    }

    fn push_prefix(&mut self, width: i32, marker: i32, other: bool) {
        self.prefixes[self.prefix_count] = Prefix {
            width,
            marker,
            other,
        };
        self.prefix_count += 1;
        self.prefix_width += if width == 0 { 2 } else { width };
        if marker != 0 {
            self.marker_pending += 1;
        }
    }

    /// Returns false when the marker was never written: the item had no content.
    fn pop_prefix(&mut self) -> bool {
        self.prefix_count -= 1;
        let prefix = self.prefixes[self.prefix_count];
        self.prefix_width -= if prefix.width == 0 { 2 } else { prefix.width };
        if prefix.marker == 0 {
            return true;
        }

        self.marker_pending -= 1;
        false
    }

    fn write_prefix(&mut self) {
        for p in 0..self.prefix_count {
            let prefix = self.prefixes[p];
            if prefix.marker != 0 {
                self.write_marker(p);
            } else if prefix.width == 0 {
                self.write_str("> ");
            } else {
                self.write_repeat(b' ', prefix.width as usize);
            }
        }
    }

    fn write_markers(&mut self, from: usize) {
        for p in from..self.prefix_count {
            if self.prefixes[p].marker != 0 {
                self.write_marker(p);
            }
        }
    }

    fn write_marker(&mut self, p: usize) {
        let prefix = self.prefixes[p];
        match prefix.marker {
            MARKER_BULLET => self.write_str(if prefix.other { "* " } else { "- " }),
            MARKER_DEFINITION => self.write_str(": "),
            marker => {
                write_number(&mut self.buf, marker - MARKER_NUMBER);
                self.write_str(if prefix.other { ") " } else { ". " });
            }
        }

        self.prefixes[p].marker = 0;
        self.marker_pending -= 1;
    }

    /// The blank line between two blocks: a quote goes on over it (">"), an indent is not needed.
    fn write_blank_line(&mut self) {
        let depth = self.break_depth.min(self.prefix_count);
        let start = self.buf.len();
        for p in 0..depth {
            let width = self.prefixes[p].width;
            if width == 0 {
                self.write_str("> ");
            } else {
                self.write_repeat(b' ', width as usize);
            }
        }
        while self.buf.len() > start && self.buf.last() == Some(&b' ') {
            self.buf.pop();
        }
    }

    // ----- inline pairs: ** * ~~ <sub> <sup> " and links -----

    fn activate(&mut self, kind: Kind) -> bool {
        let bit = bit(kind);
        if self.active & bit != 0 {
            return false;
        }

        self.active |= bit;
        self.wraps[self.wrap_count] = Wrapper {
            kind,
            opened: false,
        };
        self.wrap_count += 1;
        self.wraps_to_open += 1;
        true
    }

    fn deactivate(&mut self, kind: Kind) {
        self.wrap_count -= 1;
        let opened = self.wraps[self.wrap_count].opened;
        self.active &= !bit(kind);

        if opened {
            self.wraps_opened -= 1;
            self.write_close(kind); // right after the last text: a space seen since then goes after it
        } else {
            self.wraps_to_open -= 1;
        }
    }

    /// Starts the pairs that are not written yet; `next` is the first char of the content after them.
    fn open_wrappers(&mut self, next: char) {
        let mut in_run = false; // the last thing written is "*" or "**" of this call: the next one goes on the same run

        for w in 0..self.wrap_count {
            if self.wraps[w].opened {
                continue;
            }

            self.wraps[w].opened = true;
            self.wraps_opened += 1;

            let kind = self.wraps[w].kind;
            if !matches!(kind, Kind::Strong | Kind::Em | Kind::Del) {
                self.write_open(kind);
                in_run = false;
                continue;
            }

            let marker = match kind {
                Kind::Strong => "**",
                Kind::Em => "*",
                _ => "~~",
            };
            let star = kind != Kind::Del;
            if star && in_run {
                self.write_str(marker);
                continue;
            }

            // the char after the run of markers that starts here: "**" and "*" in a row are one run
            let mut after = w + 1;
            if star {
                while after < self.wrap_count
                    && matches!(self.wraps[after].kind, Kind::Strong | Kind::Em)
                {
                    after += 1;
                }
            }

            let after_char = if after < self.wrap_count {
                first_char(self.wraps[after].kind)
            } else {
                next
            };
            in_run = self.open_pair(kind, marker, after_char) && star;
        }

        self.wraps_to_open = 0;
    }

    fn close_wrappers(&mut self) {
        for w in (0..self.wrap_count).rev() {
            if !self.wraps[w].opened {
                continue;
            }

            self.wraps[w].opened = false;
            self.wraps_to_open += 1;
            self.write_close(self.wraps[w].kind);
        }
        self.wraps_opened = 0;
    }

    fn write_open(&mut self, kind: Kind) {
        match kind {
            Kind::Sub => self.write_str("<sub>"),
            Kind::Sup => self.write_str("<sup>"),
            Kind::Quote => self.buf.push(b'"'),
            _ => {
                // a link: "Look!" right before it would make an image of it
                if self.buf.last() == Some(&b'!') {
                    let last = self.buf.len() - 1;
                    self.buf[last] = b'\\';
                    self.buf.push(b'!');
                }
                self.buf.push(b'[');
                self.link_depth += 1;
            }
        }
    }

    fn write_close(&mut self, kind: Kind) {
        match kind {
            Kind::Strong => self.close_pair(kind, "**"),
            Kind::Em => self.close_pair(kind, "*"),
            Kind::Del => self.close_pair(kind, "~~"),
            Kind::Sub => self.write_str("</sub>"),
            Kind::Sup => self.write_str("</sup>"),
            Kind::Quote => self.buf.push(b'"'),
            _ => {
                // a link
                self.link_depth -= 1;
                self.write_str("](");
                write_url(
                    &mut self.buf,
                    prefix_of(self.link_prefix, &self.page_site, &self.page_folder),
                    &self.link_url,
                );
                if self.title_len > 0 {
                    let title = slice(
                        self.src,
                        self.title_start,
                        self.title_start + self.title_len,
                    );
                    self.write_title(title);
                }
                self.buf.push(b')');
            }
        }
    }

    /// Starts "**", "*" or "~~"; `after` is the char that follows the run of markers it starts.
    /// Returns false when nothing is written: the pair goes on from the same one that has just ended.
    fn open_pair(&mut self, kind: Kind, marker: &str, after: char) -> bool {
        // <b>a</b><b>b</b>: "**a****b**" is not read as two bold words; the two are written as one, "**ab**"
        if self.last_close == kind && self.last_close_position + marker.len() == self.buf.len() {
            self.buf.truncate(self.last_close_position);
            self.last_close = Kind::Inline;
            return false;
        }

        // "**" before a punctuation char starts emphasis only after whitespace or punctuation ("left-flanking"):
        // in "text**(x)**" it would stay two asterisks. An empty comment before it is such punctuation.
        if !self.line_empty && !self.buf.is_empty() && is_punctuation(after) {
            let before = self.last_char();
            if !is_space(before) && !is_punctuation_or_symbol(before) {
                self.write_str(EMPTY_COMMENT);
            }
        }

        self.write_str(marker);
        true
    }

    fn close_pair(&mut self, kind: Kind, marker: &str) {
        // What decides whether the run of markers this one is part of ends the emphasis is the char before the run.
        let first = marker.as_bytes()[0];
        let same_run = self.close_position == self.buf.len() && self.close_marker == first;
        let risk = if same_run {
            self.close_risk
        } else {
            !self.buf.is_empty() && is_punctuation(self.last_char())
        };

        self.last_close = kind;
        self.last_close_position = self.buf.len();
        self.write_str(marker);

        self.close_position = self.buf.len();
        self.close_marker = first;
        self.close_risk = risk;
    }

    /// The title of a link or of an image: ` "title"` after its address.
    fn write_title(&mut self, raw: &str) {
        let title = decode(raw, true);
        let title = title.trim();
        if title.is_empty() {
            return;
        }

        self.buf.extend_from_slice(b" \"");
        for c in title.chars() {
            if c == '"' || c == '\\' {
                self.buf.push(b'\\');
            }
            if c < ' ' {
                self.buf.push(b' '); // one line
            } else {
                let mut tmp = [0; 4];
                self.buf
                    .extend_from_slice(c.encode_utf8(&mut tmp).as_bytes());
            }
        }
        self.buf.push(b'"');
    }

    // ----- text -----

    /// Writes text (no markup, references decoded): whitespace collapsed to single spaces, and a backslash before
    /// every char that Markdown would read as its own where it stands. Chars that are safe there are left alone:
    /// "snake_case", "a * b", "2 < 3", "AT&T", "[1]".
    fn write_text(&mut self, text: &str) {
        let b = text.as_bytes();
        let mut i = 0;
        while i < b.len() {
            let (c, len) = char_len_at(text, i);
            if c <= ' ' || (!c.is_ascii() && c.is_whitespace()) {
                self.pending_space = true;

                // The indent of the source (a line break and a run of spaces between two tags) is passed over at once.
                let mut j = i + len;
                if j < b.len() && b[j] <= b' ' {
                    while j < b.len() && matches!(b[j], b' ' | b'\n' | b'\t' | b'\r') {
                        j += 1;
                    }
                    if j == b.len() {
                        return;
                    }
                }
                i = j;
                continue;
            }

            if self.pending() {
                self.begin_content_slow(c);
            } else if self.pending_space {
                if !self.line_empty {
                    self.buf.push(b' ');
                }
                self.pending_space = false;
            }

            if len == 1 {
                if self.block_start {
                    if let Some(last) = self.block_start_escape(text, i) {
                        i = last + 1;
                        self.line_empty = false;
                        self.block_start = false;
                        continue;
                    }
                }

                // "[text]" is plain text until "(", "[" or ":" comes right after it
                if self.bracket == self.buf.len() as isize - 1 && matches!(c, '(' | '[' | ':') {
                    let last = self.buf.len() - 1;
                    self.buf[last] = b'\\';
                    self.buf.push(b']');
                }

                if is_special(b[i]) {
                    self.escape(text, i, b[i]);
                    self.line_empty = false;
                    self.block_start = false;
                    i += 1;
                    continue;
                }
            }

            self.buf.extend_from_slice(&b[i..i + len]);
            self.line_empty = false;
            self.block_start = false;
            i += len;
        }
    }

    /// Writes one of the special chars, with a backslash where it would not be plain text.
    fn escape(&mut self, text: &str, i: usize, c: u8) {
        let next = char_at(text, i + 1); // '\0': not known, the text goes on in another tag
        let previous = self.last_char();

        let escape = match c {
            // a backslash is plain text unless it stands before something it could escape
            b'\\' => next == '\0' || next.is_ascii_punctuation(),
            // emphasis needs a "*" that touches a word: "2 * 3" is plain text
            b'*' => self.line_empty || previous != ' ' || next == '\0' || !is_space(next),
            // inside a word "_" is plain text: snake_case
            b'_' => !is_letter_or_digit(previous) || !is_letter_or_digit(next),
            // in a list item "[ ]" and "[x]" would be read as the checkbox of a task
            b'[' => self.link_depth > 0 || (self.prefix_count > 0 && is_task_box(text, i)),
            b']' => {
                let escape = self.link_depth > 0;
                if !escape {
                    self.bracket = self.buf.len() as isize;
                }
                escape
            }
            // a tag or an autolink: "2 < 3" is plain text
            b'<' => next == '\0' || next.is_ascii_alphabetic() || matches!(next, '/' | '!' | '?'),
            b'&' => is_reference(text.as_bytes(), i),
            b'|' => self.cell_depth > 0,
            // strikethrough is "~~": "~5 minutes" is plain text
            b'~' => next == '~' || previous == '~',
            _ => true, // '`'
        };

        if escape {
            self.buf.push(b'\\');
        }
        self.buf.push(c);
    }

    /// The first char of a block: what would start a heading, a list, a quote, a rule or a table there gets a
    /// backslash. Returns the index of the last byte written when more than the backslash was written.
    fn block_start_escape(&mut self, text: &str, i: usize) -> Option<usize> {
        let b = text.as_bytes();
        let c = b[i];
        let next = char_at(text, i + 1);

        match c {
            b'#' => {
                // "# heading": up to six '#' and a space
                let mut end = i + 1;
                while end < b.len() && b[end] == b'#' {
                    end += 1;
                }
                if end - i <= 6 && (end == b.len() || is_space(char_at(text, end))) {
                    self.buf.push(b'\\');
                }
            }
            b'>' => self.buf.push(b'\\'),
            b'+' => {
                if next == '\0' || is_space(next) {
                    self.buf.push(b'\\');
                }
            }
            b'-' => {
                if next == '\0' || is_space(next) || is_rule_line(b, i) {
                    self.buf.push(b'\\');
                }
            }
            b'=' | b'|' | b':' => {
                if is_rule_line(b, i) {
                    self.buf.push(b'\\');
                }
            }
            b'0'..=b'9' => {
                // "1. item", "1) item": up to nine digits
                let mut end = i + 1;
                while end < b.len() && end - i < 9 && b[end].is_ascii_digit() {
                    end += 1;
                }
                if end < b.len()
                    && matches!(b[end], b'.' | b')')
                    && (end + 1 == b.len() || is_space(char_at(text, end + 1)))
                {
                    self.buf.extend_from_slice(&b[i..end]);
                    self.buf.push(b'\\');
                    self.buf.push(b[end]);
                    return Some(end);
                }
            }
            _ => {}
        }

        None
    }

    // ----- tables: a table of data is written as a GitHub table, any other one as the blocks in its cells -----

    fn open_table(&mut self, index: usize, node: &NodeData, container: bool) {
        if self.in_table {
            return;
        }

        self.brk(BLANK);
        if !container {
            return;
        }

        if self.in_heading || self.cell_depth > 0 || !self.scan_table(index, node) {
            self.push(node, Kind::Block, 0, 0, 0);
            return;
        }

        self.in_table = true;
        self.gap = true;
        self.push(node, Kind::Table, 0, 0, 0);
    }

    fn close_table(&mut self) {
        if self.table.row_open {
            self.end_row();
        }

        self.in_table = false;
        self.gap = false;
        self.covered.clear();
        self.brk(BLANK);
    }

    fn open_row(&mut self, node: &NodeData, container: bool) {
        if !self.in_table {
            self.brk(BLANK);
            if container {
                self.push(node, Kind::Block, 0, 0, 0);
            }
            return;
        }

        if self.cell_depth > 0 {
            return;
        }
        if self.table.row_open {
            self.end_row();
        }
        self.begin_row(if container {
            node.end as usize
        } else {
            self.table.end
        });
    }

    fn open_cell(&mut self, index: usize, node: &NodeData, container: bool) {
        if !self.in_table {
            self.brk(BLANK);
            if container {
                self.push(node, Kind::Block, 0, 0, 0);
            }
            return;
        }

        if self.cell_depth > 0 {
            self.pending_space = true;
            return;
        }

        if !self.table.row_open {
            self.begin_row(self.table.end); // a cell outside any <tr>
        }

        let (colspan, rowspan) = if self.table.spans {
            self.read_spans(index)
        } else {
            (1, 1)
        };

        // the columns a cell of a row above reaches down to
        let free = self.first_free(self.table.column);
        while self.table.column < free {
            self.write_str("  |");
            self.table.column += 1;
        }

        self.buf.push(b' ');
        self.cell_depth = 1;
        self.gap = false;
        self.cell_prefix_base = self.prefix_count;
        self.line_empty = true;
        self.block_start = false;
        self.pending_space = false;
        self.brk = NONE;

        if container {
            self.push(node, Kind::TableCell, colspan, rowspan, 0);
        } else {
            self.close_cell(colspan, rowspan);
        }
    }

    fn close_cell(&mut self, colspan: i32, rowspan: i32) {
        if self.wraps_opened > 0 {
            self.close_wrappers();
        }
        self.pending_space = false;
        self.brk = NONE;
        self.break_depth = usize::MAX;

        self.write_str(" |");
        for _ in 1..colspan {
            self.write_str("  |");
        }

        if rowspan > 1 {
            self.cover(self.table.column, colspan, rowspan);
        }
        self.table.column += colspan;

        self.cell_depth = 0;
        self.gap = true;
        self.line_empty = false;
    }

    /// <caption>: a paragraph before the table.
    fn open_caption(&mut self, node: &NodeData, container: bool) -> bool {
        if !self.in_table {
            self.brk(BLANK);
            if container {
                self.push(node, Kind::Block, 0, 0, 0);
            }
            return false;
        }

        if !container {
            return false;
        }
        if self.cell_depth > 0 || self.table.row_open || self.table.rows > 0 {
            return true; // no place for it after the rows
        }

        self.gap = false;
        self.push(node, Kind::Caption, 0, 0, 0);
        false
    }

    fn begin_row(&mut self, row_end: usize) {
        if self.table.rows == 0 && !self.table.header_row {
            // a Markdown table starts with a heading row: an empty one when the table has none
            self.start_line();
            self.write_cells(self.table.columns, "  |");
            self.new_line(false);
            self.write_cells(self.table.columns, " --- |");
            self.brk = LINE;
        }

        self.start_line();
        self.buf.push(b'|');
        self.table.row_open = true;
        self.table.row_end = row_end;
        self.table.column = 0;
        self.line_empty = false;
        self.block_start = false;
    }

    fn end_row(&mut self) {
        // every row has all the columns
        while self.table.column < self.table.columns {
            self.write_str("  |");
            self.table.column += 1;
        }

        self.table.row_open = false;
        self.uncover_row(0);

        if self.table.rows == 0 && self.table.header_row {
            self.new_line(false);
            self.write_cells(self.table.columns, " --- |");
        }

        self.table.rows += 1;
        self.brk = LINE;
    }

    fn write_cells(&mut self, count: i32, cell: &str) {
        self.buf.push(b'|');
        for _ in 0..count {
            self.write_str(cell);
        }
    }

    // ----- rowspan -----

    /// The first column from `column` on that no cell of a row above covers.
    fn first_free(&self, mut column: i32) -> i32 {
        while (column as usize) < self.covered.len() && self.covered[column as usize] > 0 {
            column += 1;
        }
        column
    }

    /// A cell at `column` also takes the place of cells in the rows below.
    fn cover(&mut self, column: i32, colspan: i32, rowspan: i32) {
        let end = (column + colspan) as usize;
        if end > self.covered.len() {
            self.covered.resize(end, 0);
        }
        for c in column as usize..end {
            self.covered[c] = rowspan;
        }
    }

    /// Ends a row for the cells that reach down from it and from the rows above. Returns the width of the row:
    /// `width`, or more if a cell from above covers a column further to the right.
    fn uncover_row(&mut self, mut width: i32) -> i32 {
        for c in 0..self.covered.len() {
            if self.covered[c] <= 0 {
                continue;
            }
            if c as i32 >= width {
                width = c as i32 + 1;
            }
            self.covered[c] -= 1;
        }
        width
    }

    fn read_spans(&self, index: usize) -> (i32, i32) {
        let (mut colspan, mut rowspan) = (1, 1);

        let mut scanner = self.scanner(index);
        while let Some(a) = scanner.next_attr() {
            let name = scanner.name(&a);
            if name.len() != 7 || a.value_start.is_none() {
                continue;
            }

            let value = scanner.value(&a);
            // the limits of the HTML standard
            if name.eq_ignore_ascii_case("colspan") {
                colspan = parse_span(value, 1000);
            } else if name.eq_ignore_ascii_case("rowspan") {
                rowspan = parse_span(value, 65534);
            }
        }
        (colspan, rowspan)
    }

    // ----- what kind of table -----

    /// Reads the table once before it is written: how many columns it has, whether its first row is a heading row,
    /// and whether it is a table of data at all. Returns false for a table that is written as plain blocks: one with
    /// a table inside or with a single column (a page layout), one row of blocks, `role="presentation"`.
    /// The rows and cells are counted exactly as they are written afterwards.
    fn scan_table(&mut self, index: usize, table: &NodeData) -> bool {
        let nodes = self.nodes;
        let count = nodes.len();
        let end = table.end;
        let mut cell_end: i32 = -1;
        let mut scan = TableScan::default();

        let mut j = index + 1;
        while j < count {
            let node = &nodes[j];
            if node.start > end {
                break;
            }

            let key = node.key;
            let kind = if key >= 0 {
                KINDS[key as usize]
            } else {
                Kind::Inline
            };
            if kind == Kind::Inline {
                j += 1;
                continue;
            }

            if scan.row_open
                && node.start as usize > scan.row_end
                && node.start > cell_end
                && !self.end_scan_row(&mut scan)
            {
                self.covered.clear();
                return false;
            }

            match kind {
                Kind::Table => {
                    self.covered.clear();
                    return false;
                }

                Kind::Skip => {
                    while j + 1 < count && nodes[j + 1].start <= node.end {
                        j += 1;
                    }
                }

                Kind::TableRow => {
                    if node.start >= cell_end {
                        if scan.row_open && !self.end_scan_row(&mut scan) {
                            self.covered.clear();
                            return false;
                        }

                        let container = node.inner_start > 0 && node.inner_end > 0;
                        begin_scan_row(&mut scan, if container { node.end } else { end } as usize);
                        scan.row_in_head = node.parent >= 0
                            && nodes[node.parent as usize].key == Tag::THEAD.0 as i16;
                    }
                }

                Kind::TableCell => {
                    if node.start >= cell_end {
                        if !scan.row_open {
                            begin_scan_row(&mut scan, end as usize);
                        }

                        let (mut colspan, mut rowspan) = (1, 1);
                        let open = slice(
                            self.src,
                            node.start as usize,
                            crate::attributes::open_tag_end(Node {
                                doc: self.doc,
                                index: j as u32,
                            }),
                        );
                        if index_fold(open.as_bytes(), b"span").is_some() {
                            (colspan, rowspan) = self.read_spans(j);
                            if colspan > 1 || rowspan > 1 {
                                scan.spans = true;
                            }
                        }

                        scan.column = self.first_free(scan.column);
                        if rowspan > 1 {
                            self.cover(scan.column, colspan, rowspan);
                        }
                        scan.column += colspan;

                        scan.cells += 1;
                        scan.row_cells += 1;
                        if key != Tag::TH.0 as i16 {
                            scan.row_all_headings = false;
                        }
                        cell_end = node.end;
                    }
                }

                Kind::Block
                | Kind::Heading
                | Kind::Pre
                | Kind::Hr
                | Kind::List
                | Kind::OrderedList
                | Kind::ListItem
                | Kind::Blockquote
                | Kind::Term
                | Kind::Definition
                    if node.start < cell_end =>
                {
                    scan.blocks = true;
                }

                _ => {}
            }
            j += 1;
        }

        let fits = !scan.row_open || self.end_scan_row(&mut scan);
        self.covered.clear();

        if !fits || scan.columns < 2 || (scan.rows == 1 && !scan.header_row && scan.blocks) {
            return false;
        }

        let role = self.attribute(index, "role").trim();
        if role.eq_ignore_ascii_case("presentation") || role.eq_ignore_ascii_case("none") {
            return false;
        }

        self.pad_budget -= padding_cost(&scan);

        self.table = TableState {
            end: end as usize,
            columns: scan.columns,
            header_row: scan.header_row,
            spans: scan.spans,
            ..TableState::default()
        };
        true
    }

    /// Ends a row of the scan. False when the table already needs more padding than the page may get: the empty
    /// cells only grow from row to row, so it is written as blocks, and the scan stops here. Ending a row costs as
    /// many steps as the row is wide, which is never more than its cells and empty cells: stopping at the budget
    /// keeps the scan linear (a cell with a big colspan and rowspan above many rows made it quadratic).
    fn end_scan_row(&mut self, scan: &mut TableScan) -> bool {
        let width = self.uncover_row(scan.column);
        if width > scan.columns {
            scan.columns = width;
        }

        // the heading row: the row of a <thead>, or a first row of <th> only
        if scan.rows == 0 {
            scan.header_row = scan.row_in_head || (scan.row_cells > 0 && scan.row_all_headings);
        }

        scan.rows += 1;
        scan.row_open = false;
        padding_cost(scan) <= self.pad_budget
    }
}

fn begin_scan_row(scan: &mut TableScan, row_end: usize) {
    scan.row_open = true;
    scan.row_end = row_end;
    scan.column = 0;
    scan.row_cells = 0;
    scan.row_in_head = false;
    scan.row_all_headings = true;
}

/// The bytes the empty cells of the table and its delimiter row add to the Markdown.
fn padding_cost(scan: &TableScan) -> i64 {
    let empty = scan.rows as i64 * scan.columns as i64 - scan.cells as i64;
    empty * 3 + scan.columns as i64 * 12
}

fn parse_span(value: &str, max: i32) -> i32 {
    let mut span = 0;
    for c in value.trim_start().bytes() {
        if !c.is_ascii_digit() {
            break;
        }
        span = span * 10 + (c - b'0') as i32;
        if span > max {
            return max;
        }
    }
    if span == 0 {
        1
    } else {
        span
    }
}

#[inline]
fn bit(kind: Kind) -> u32 {
    1 << (kind as u8 - Kind::Strong as u8)
}

/// The first char of what starts a pair.
fn first_char(kind: Kind) -> char {
    match kind {
        Kind::Strong | Kind::Em => '*',
        Kind::Del => '~',
        Kind::Quote => '"',
        Kind::Link => '[',
        _ => '<',
    }
}

fn prefix_of<'s>(
    kind: UrlPrefix,
    site: &'s Option<String>,
    folder: &'s Option<String>,
) -> Option<&'s str> {
    match kind {
        UrlPrefix::None => None,
        UrlPrefix::Site => site.as_deref(),
        UrlPrefix::Folder => folder.as_deref(),
    }
}

fn starts_with_fold(s: &str, prefix: &str) -> bool {
    s.len() >= prefix.len() && s.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

/// A link that is made absolute by putting it after the address of the site or of the folder of the page:
/// a path of plain chars with nothing to resolve in it (no "." or ".." names, no "//", no percent-escapes),
/// that starts with "/" or with a name.
fn is_plain_path(link: &str) -> bool {
    let b = link.as_bytes();
    let first = b[0];
    let bad_start = if first == b'/' {
        b.len() > 1 && b[1] == b'/'
    } else {
        !first.is_ascii_alphanumeric()
    };
    if bad_start {
        return false;
    }
    if !b
        .iter()
        .all(|&c| c.is_ascii_alphanumeric() || b"-._~/?=&#+,;".contains(&c))
    {
        return false;
    }

    // a name that is or ends with a dot, an empty name, an empty query or fragment
    !link.contains("/.")
        && !link.contains("./")
        && !link.contains("//")
        && !matches!(b[b.len() - 1], b'.' | b'?' | b'#')
        && !link.contains(".?")
        && !link.contains(".#")
}

/// An address worth writing: not a script and not a file packed into the page.
fn is_usable_url(url: &str) -> bool {
    if url.is_empty() {
        return false;
    }

    // every scheme left out has a ':' among its first chars
    let head = &url.as_bytes()[..url.len().min(12)];
    let Some(colon) = index_byte(head, b':') else {
        return true;
    };

    let scheme = &head[..colon];
    !scheme.eq_ignore_ascii_case(b"javascript")
        && !scheme.eq_ignore_ascii_case(b"vbscript")
        && !scheme.eq_ignore_ascii_case(b"data")
}

/// The address of a link, `prefix` and `url` in a row: without spaces, and with parentheses only when they pair up.
fn write_url(buf: &mut Vec<u8>, prefix: Option<&str>, url: &str) {
    // the parentheses of the whole address
    let mut open = 0;
    if let Some(p) = prefix {
        if p.contains(['(', ')']) {
            open = count_parentheses(p, open);
        }
    }
    if open >= 0 {
        open = count_parentheses(url, open);
    }
    let paired = open == 0;

    if let Some(p) = prefix {
        write_url_part(buf, p, paired);
    }
    write_url_part(buf, url, paired);
}

/// How many "(" are open after `url`; -1 when a ")" has none.
fn count_parentheses(url: &str, mut open: i32) -> i32 {
    for &c in url.as_bytes() {
        if c == b'(' {
            open += 1;
        } else if c == b')' {
            open -= 1;
            if open < 0 {
                return -1;
            }
        }
    }
    open
}

fn write_url_part(buf: &mut Vec<u8>, url: &str, paired: bool) {
    for &c in url.as_bytes() {
        match c {
            b' ' => buf.extend_from_slice(b"%20"),
            b'<' => buf.extend_from_slice(b"%3C"),
            b'>' => buf.extend_from_slice(b"%3E"),
            b'\\' => buf.extend_from_slice(b"%5C"),
            b'(' if !paired => buf.extend_from_slice(b"%28"),
            b')' if !paired => buf.extend_from_slice(b"%29"),
            _ => {
                if c > b' ' {
                    buf.push(c); // tabs and line breaks are not part of an address
                }
            }
        }
    }
}

fn write_number(buf: &mut Vec<u8>, mut n: i32) {
    let mut digits = [0u8; 10];
    let mut i = digits.len();
    loop {
        i -= 1;
        digits[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    buf.extend_from_slice(&digits[i..]);
}

fn digits(mut n: i32) -> i32 {
    let mut digits = 1;
    while n >= 10 {
        n /= 10;
        digits += 1;
    }
    digits
}

// The chars that may need a backslash wherever they stand. '#', '-', '+', '>', '=' and digits only start
// something at the start of a block: see block_start_escape.
#[inline]
fn is_special(c: u8) -> bool {
    matches!(
        c,
        b'\\' | b'`' | b'*' | b'_' | b'[' | b']' | b'<' | b'&' | b'|' | b'~'
    )
}

/// Whether the text from `i` on has only what a rule ("---"), a heading underline ("===") or the second line
/// of a table ("--- | ---") is made of.
fn is_rule_line(b: &[u8], i: usize) -> bool {
    b[i..]
        .iter()
        .all(|c| matches!(c, b'-' | b'=' | b'_' | b'*' | b'|' | b':' | b' ' | b'\t'))
}

/// Whether the '[' at `i` starts "[ ]" or "[x]".
fn is_task_box(text: &str, i: usize) -> bool {
    let b = text.as_bytes();
    let mut end = i + 1;
    if end < b.len() && matches!(b[end], b'x' | b'X') {
        end += 1;
    } else {
        // written as one space
        while end < b.len() {
            let (c, len) = char_len_at(text, end);
            if !is_space(c) {
                break;
            }
            end += len;
        }
        if end == i + 1 {
            return false;
        }
    }
    end < b.len() && b[end] == b']'
}

/// Whether the '&' at `i` starts what looks like a character reference: "&copy;", "&#169;".
fn is_reference(b: &[u8], i: usize) -> bool {
    let mut start = i + 1;
    if start < b.len() && b[start] == b'#' {
        start += 1;
    }

    let mut end = start;
    while end < b.len() && end - start < 32 && b[end].is_ascii_alphanumeric() {
        end += 1;
    }
    end > start && end < b.len() && b[end] == b';'
}

fn longest_run(text: &str, c: u8) -> usize {
    let mut longest = 0;
    let mut run = 0;
    for &b in text.as_bytes() {
        if b == c {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 0;
        }
    }
    longest
}

fn language_of(mut classes: &str) -> &str {
    loop {
        classes = classes.trim_start();
        if classes.is_empty() {
            return "";
        }
        let end = classes.find(char::is_whitespace).unwrap_or(classes.len());
        let name = &classes[..end];
        classes = &classes[end..];

        let prefix = if starts_with_fold(name, "language-") {
            9
        } else if starts_with_fold(name, "lang-") {
            5
        } else {
            continue;
        };
        if name.len() == prefix || name.len() > prefix + 32 {
            continue;
        }

        let name = &name[prefix..];
        if name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'-' | b'#' | b'.' | b'_'))
        {
            return name;
        }
    }
}

/// The text without what is left of the markup in it (end tags, a tag cut off by the next one) and with its
/// character references decoded.
fn clean(text: &str, dst: &mut String) {
    let b = text.as_bytes();
    let mut copied = 0;
    let mut i = 0;
    while let Some(found) = memchr::memchr2(b'<', b'&', &b[i..]) {
        i += found;
        if b[i] == b'<' {
            if is_markup_start(b, i) {
                dst.push_str(&text[copied..i]);
                match index_byte(&b[i + 1..], b'>') {
                    None => return, // an unfinished tag: the rest is markup
                    Some(close) => {
                        i += close + 2;
                        copied = i;
                        continue;
                    }
                }
            }
        } else if let Some((n, r)) = reference(&b[i + 1..]) {
            dst.push_str(&text[copied..i]);
            dst.push(r.first());
            dst.push_str(r.rest());
            i += n + 1;
            copied = i;
            continue;
        }
        i += 1;
    }
    dst.push_str(&text[copied..]);
}

/// The text of a piece of the source in `dst`: tags, comments and invisible content removed, character references
/// decoded. Whitespace is collapsed and trimmed, or with `preserve` kept as written (line breaks as LF, <br> as a
/// line break). `raw`: the content is text only, nothing in it is a tag or a character reference.
fn collect_text(text: &str, preserve: bool, raw: bool, dst: &mut String) {
    let b = text.as_bytes();
    let mut space = false;
    let mut i = 0;
    while i < b.len() {
        let c0 = b[i];
        if c0 == b'<' && !raw && is_markup_start(b, i) {
            if preserve && is_line_break_tag(text, i) {
                dst.push('\n');
            }
            match skip_markup(b, i) {
                None => break,
                Some(last) => {
                    i = last + 1;
                    continue;
                }
            }
        }

        let (mut c, rest, next) = if c0 == b'&' && !raw {
            match reference(&b[i + 1..]) {
                Some((n, r)) => (r.first(), r.rest(), i + 1 + n),
                None => ('&', "", i + 1),
            }
        } else {
            let (c, len) = char_len_at(text, i);
            (c, "", i + len)
        };

        if preserve {
            if c == '\r' {
                // CR LF and a lone CR are line breaks, as a browser reads the page
                if next < b.len() && b[next] == b'\n' {
                    i = next;
                    continue;
                }
                c = '\n';
            }
            dst.push(c);
        } else if is_space(c) {
            space = !dst.is_empty();
            i = next;
            continue;
        } else {
            if space {
                dst.push(' ');
                space = false;
            }
            dst.push(c);
        }

        dst.push_str(rest);
        i = next;
    }
}

/// Whether the tag at `i` is a <br>.
fn is_line_break_tag(text: &str, i: usize) -> bool {
    let b = text.as_bytes();
    i + 3 < b.len()
        && b[i + 1] | 0x20 == b'b'
        && b[i + 2] | 0x20 == b'r'
        && (matches!(b[i + 3], b'>' | b'/') || char_at(text, i + 3).is_whitespace())
}
