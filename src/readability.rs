//! The main content of a page by the method of Mozilla's Readability (the reader view of Firefox), on the tag list
//! as the parser recorded it: nothing is removed or moved, what Readability removes is marked. A port of
//! `ArticleExtractor` of z3l.FastHtmlParser; lengths are counted in UTF-16 code units, as .NET (and JavaScript)
//! count them, so the thresholds give the same results.
//!
//! 1. Scripts, styles, form controls, menus, hidden elements and, by their class and id, the parts that are unlikely
//!    to be content (sidebars, comments, footers, ads) are marked as left out.
//! 2. The text of every element is counted once, in one pass: its length, commas and the text of its links.
//! 3. Each paragraph (p, pre, td, a div with no blocks in it, the loose text of a div) of 25 chars and more gives
//!    points to its parent, half of them to the grandparent and less to the next three ancestors; an ancestor starts
//!    with points for its tag and its class and id. The points of an element are lowered by the share of link text.
//! 4. The element with most points, moved up the tree where its ancestors are as good, is the article, together with
//!    those of its siblings that are good enough.
//! 5. In the article, the parts that look like lists of links, forms, share buttons or ads are left out, and the rest
//!    is written by the sanitizer with the attributes of content only.
//! 6. When the article has less than 500 chars of text, it is looked for again with fewer rules, and the longest one
//!    is taken.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, OnceLock};

use crate::chars::{index_fold, FxHashMap};
use crate::decode::{decode, match_named, match_numeric};
use crate::json::JsonValue;
use crate::links::{is_absolute_link, resolve};
use crate::names::TAG_COUNT;
use crate::parse::{is_markup_start, TABLES};
use crate::readability_chars::{LOWER_KEPT, WORD};
use crate::sanitize::{Policy, Scanner, Writer};
use crate::textlines::{html_to_text, html_to_text_line_breaks};
use crate::{by, Document, NodeData, SanitizeOptions, Tag, NO_CUSTOM};

/// The main content of a page, as [`Document::article`] found it: the text of the article without the menus,
/// sidebars, comments, ads and footers around it, and what the page says about it (title, author, date, site, image).
#[derive(Clone, Debug)]
pub struct Article {
    /// The title: from the page's metadata (JSON-LD, Open Graph, Twitter, Dublin Core), otherwise its `<title>`
    /// without the site name, or its only `<h1>`. None when the page has none.
    pub title: Option<String>,
    /// The author: from the metadata, otherwise from a byline in the page ("By John Smith"). None when not found.
    pub byline: Option<String>,
    /// A short description: from the metadata, otherwise the first paragraph of the article.
    pub excerpt: Option<String>,
    /// The name of the site (`og:site_name`, the publisher in JSON-LD). None when not found.
    pub site_name: Option<String>,
    /// The publication time as the page gives it (`datePublished`, `article:published_time`), usually ISO 8601.
    /// None when not found.
    pub published_time: Option<String>,
    /// The main image (`og:image`, `twitter:image`, the image in JSON-LD): an http or https address, absolute when
    /// the page has a URL. None when not found.
    pub image: Option<String>,
    /// The language of the page (`<html lang>`). None when not given.
    pub language: Option<String>,
    /// The article as clean HTML: paragraphs, headings, lists, tables, links, images, quotes and code, without
    /// scripts, styles, classes, ids, forms and the parts that are not the article. Links and images are absolute
    /// when the page has a URL. It is safe to show: it is written by the sanitizer ([`Document::sanitize`]).
    pub content: String,
    page_url: Option<String>,
    text: OnceLock<String>,
}

impl Article {
    /// The text of the article, with its paragraphs and lines ([`html_to_text_line_breaks`] of the content).
    pub fn text_content(&self) -> &str {
        self.text
            .get_or_init(|| html_to_text_line_breaks(&self.content))
    }

    /// The article as Markdown: headings, lists, links, images, tables, code blocks and quotes.
    pub fn markdown(&self) -> String {
        match &self.page_url {
            Some(url) => Document::parse_with_url(self.content.as_str(), url).markdown(),
            None => Document::parse(self.content.as_str()).markdown(),
        }
    }

    /// The length of [`text_content`](Self::text_content) in UTF-16 code units, as Readability (JavaScript) and
    /// .NET count it; `text_content().len()` is its length in bytes.
    pub fn length(&self) -> usize {
        len16(self.text_content())
    }
}

impl Document {
    /// The article of the page, by the method of Mozilla's Readability (the reader view of Firefox): the main content
    /// without the menus, sidebars, comments, ads and footers around it, with its title, author, date, site and
    /// image. None for a page in which no text was found.
    ///
    /// The page is not changed: the parts that are not the article are marked in the tag list, its text is counted
    /// in one pass, and the article is written as clean HTML by the sanitizer ([`Article::content`]), from which
    /// [`Article::markdown`] and [`Article::text_content`] are made. Parse the page with its URL
    /// ([`Document::parse_with_url`]) to get absolute links and images.
    ///
    /// ```
    /// use fasthtmlparser::Document;
    ///
    /// let text = "The quick brown fox jumps over the lazy dog, again and again, while the reporters watch.";
    /// let html = format!(
    ///     r#"<html lang="en"><head><title>Foxes and dogs: a story of a long morning | News</title></head><body>
    ///        <nav><a href="/">Home</a> <a href="/news">News</a></nav>
    ///        <article><p>{text}</p><p>{text} <a href="/more">More</a>.</p><p>{text}</p></article>
    ///        <footer>Copyright 2026</footer></body></html>"#
    /// );
    /// let doc = Document::parse_with_url(html, "https://example.com/news/1");
    ///
    /// let article = doc.article().unwrap();
    /// assert_eq!(article.title.as_deref(), Some("Foxes and dogs: a story of a long morning"));
    /// assert_eq!(article.language.as_deref(), Some("en"));
    /// assert!(article.content.contains(r#"<a href="https://example.com/more">More</a>"#));
    /// assert!(!article.text_content().contains("Copyright"));
    /// ```
    pub fn article(&self) -> Option<Article> {
        if self.nodes.is_empty() {
            return None;
        }
        Extractor::new(self).run()
    }

    /// A quick test of whether the page has an article to take: enough paragraphs of text that are shown and are not
    /// in parts that look like sidebars or comments (Readability's `isProbablyReaderable`), with a paragraph of 140
    /// chars and more counting and a score of 20. Much faster than [`article`](Self::article): use it to pass over
    /// lists, search results and other pages without an article.
    pub fn is_probably_readable(&self) -> bool {
        self.is_probably_readable_with(140, 20.0)
    }

    /// [`is_probably_readable`](Self::is_probably_readable) with its limits: a paragraph counts when it has at least
    /// `min_content_length` chars of text (UTF-16 code units); the page is readable when the paragraphs give more
    /// than `min_score`, each one the square root of its length less `min_content_length`.
    pub fn is_probably_readable_with(&self, min_content_length: usize, min_score: f64) -> bool {
        probably_readable(self, min_content_length, min_score)
    }
}

/// The article of a page given as a string of HTML, see [`Document::article`]; `page_url` makes its links and images
/// absolute. None for empty HTML and for a page in which no text was found.
pub fn html_to_article(html: &str, page_url: Option<&str>) -> Option<Article> {
    if html.is_empty() {
        return None;
    }
    match page_url {
        Some(url) => Document::parse_with_url(html, url).article(),
        None => Document::parse(html).article(),
    }
}

/// Whether a page given as a string of HTML probably has an article, see [`Document::is_probably_readable`].
pub fn is_probably_readable(html: &str) -> bool {
    !html.is_empty() && Document::parse(html).is_probably_readable()
}

// ----- the constants -----

const FLAG_STRIP_UNLIKELYS: u8 = 1;
const FLAG_WEIGHT_CLASSES: u8 = 2;
const FLAG_CLEAN_CONDITIONALLY: u8 = 4;
const CHAR_THRESHOLD: usize = 500;
const TOP_CANDIDATES: usize = 5;

/// A byline, a title heading, an ad label are short: an element with more markup than this is none of them, and its
/// text is not read (on deeply nested markup reading it for every element would take quadratic time).
const SHORT_ELEMENT_CHARS: usize = 4096;

// _attributes
const HIDDEN: u8 = 1;
const UNLIKELY_ROLE: u8 = 2;
const AUTHOR_MARK: u8 = 4;
const HASH_LINK: u8 = 8;
const PRESENTATION: u8 = 16;
const ITEMPROP_NAME: u8 = 32;
const MODAL_DIALOG: u8 = 64;
// _tableHints
const NOT_DATA_TABLE: u8 = 1;
const HAS_SUMMARY: u8 = 2;
// _ancestors
const IN_TABLE: u8 = 1;
const IN_CODE: u8 = 2;
const IN_FIGURE: u8 = 4;
// what the class and id say, read once (Readability's patterns do not change between the attempts)
const M_UNLIKELY: u8 = 1; // unlikely and not maybe a candidate
const M_BYLINE: u8 = 2;
const M_SHARE: u8 = 4;

const fn k(t: Tag) -> i32 {
    t.0 as i32
}

const fn tag_flags(tags: &[Tag]) -> [bool; TAG_COUNT] {
    let mut f = [false; TAG_COUNT];
    let mut i = 0;
    while i < tags.len() {
        f[tags[i].0 as usize] = true;
        i += 1;
    }
    f
}

#[rustfmt::skip]
static REMOVED_TAGS: [bool; TAG_COUNT] = tag_flags(&[
    Tag::SCRIPT, Tag::STYLE, Tag::NOSCRIPT, Tag::TEMPLATE, Tag::TITLE, Tag::META, Tag::LINK, Tag::BASE, Tag::SVG,
    Tag::IFRAME, Tag::OBJECT, Tag::EMBED, Tag::APPLET, Tag::CANVAS, Tag::AUDIO, Tag::VIDEO, Tag::BUTTON,
    Tag::SELECT, Tag::TEXTAREA, Tag::INPUT, Tag::OPTION, Tag::OPTGROUP, Tag::DATALIST, Tag::DIALOG, Tag::FRAMESET,
    Tag::FRAME, Tag::NOEMBED, Tag::NOFRAMES, Tag::PARAM, Tag::SOURCE, Tag::TRACK, Tag::MAP, Tag::AREA,
]);

/// The tags whose presence makes a div a container rather than a paragraph (Readability's DIV_TO_P_ELEMS).
#[rustfmt::skip]
static DIV_TO_P_TAGS: [bool; TAG_COUNT] = tag_flags(&[
    Tag::BLOCKQUOTE, Tag::DL, Tag::DIV, Tag::IMG, Tag::OL, Tag::P, Tag::PRE, Tag::TABLE, Tag::UL,
]);

/// The tags that end a run of loose text in a div.
#[rustfmt::skip]
static BLOCK_TAGS: [bool; TAG_COUNT] = tag_flags(&[
    Tag::ADDRESS, Tag::ARTICLE, Tag::ASIDE, Tag::BLOCKQUOTE, Tag::DETAILS, Tag::DIALOG, Tag::DD, Tag::DIV, Tag::DL,
    Tag::DT, Tag::FIELDSET, Tag::FIGCAPTION, Tag::FIGURE, Tag::FOOTER, Tag::FORM, Tag::H1, Tag::H2, Tag::H3,
    Tag::H4, Tag::H5, Tag::H6, Tag::HEADER, Tag::HGROUP, Tag::HR, Tag::LI, Tag::MAIN, Tag::NAV, Tag::OL, Tag::P,
    Tag::PRE, Tag::SECTION, Tag::TABLE, Tag::UL, Tag::TR, Tag::TD, Tag::TH, Tag::TBODY, Tag::THEAD, Tag::TFOOT,
    Tag::CAPTION, Tag::IMG, Tag::BODY, Tag::HTML,
]);

/// Readability's "textish" tags of _getTextDensity: span, li, td and DIV_TO_P_ELEMS.
#[rustfmt::skip]
static TEXTISH_TAGS: [bool; TAG_COUNT] = tag_flags(&[
    Tag::SPAN, Tag::LI, Tag::TD, Tag::BLOCKQUOTE, Tag::DL, Tag::DIV, Tag::IMG, Tag::OL, Tag::P, Tag::PRE,
    Tag::TABLE, Tag::UL,
]);

#[rustfmt::skip]
const UNLIKELY_ROLES: [&str; 7] = [
    "menu", "menubar", "complementary", "navigation", "alert", "alertdialog", "dialog",
];

/// What the article keeps: the tags and attributes of content, no classes, ids or styles.
#[rustfmt::skip]
static CONTENT_OPTIONS: LazyLock<SanitizeOptions> = LazyLock::new(|| {
    let mut o = SanitizeOptions::default();
    // the text of a formula stays, as text
    o.removed_with_content.remove("math");
    o.allowed_tags = [
        "a", "abbr", "address", "article", "b", "bdi", "bdo", "big", "blockquote", "br", "caption", "center",
        "cite", "code", "col", "colgroup", "data", "dd", "del", "details", "dfn", "div", "dl", "dt", "em",
        "figcaption", "figure", "h1", "h2", "h3", "h4", "h5", "h6", "header", "hr", "i", "img", "ins", "kbd", "li",
        "main", "mark", "ol", "p", "picture", "pre", "q", "rp", "rt", "ruby", "s", "samp", "section", "small",
        "source", "span", "strike", "strong", "sub", "summary", "sup", "table", "tbody", "td", "tfoot", "th",
        "thead", "time", "tr", "tt", "u", "ul", "var", "wbr",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    o.allowed_attributes = [
        "abbr", "alt", "cite", "colspan", "datetime", "dir", "headers", "height", "href", "lang",
        "open", "reversed", "rowspan", "scope", "sizes", "span", "src", "srcset", "start", "title",
        "type", "value", "width",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    o
});

static CONTENT_POLICY: LazyLock<Policy<'static>> = LazyLock::new(|| {
    let mut p = Policy::new(&CONTENT_OPTIONS);
    p.lazy_images = true;
    p
});

// ----- the extractor -----

#[derive(Clone, Copy, Default)]
struct Stats {
    own: i32,
    text: i32,
    commas: i32,
    link: i32, // the text of links, a "#" link counted at 0.3
    inline_text: i32,
    inline_commas: i32,
    inline_link: i32, // the text that no block inside the element holds
    p: i32,
    img: i32,
    li: i32,
    input: i32,
    embed: i32,
    tr: i32,
    td: i32,
    th: i32,
    tables: i32,
    heading_text: i32,
    list_text: i32,
    textish_text: i32,
    words: i32,     // non-whitespace chars of the element's own text
    all_words: i32, // the same of all its text
    elements: i32,  // child elements that are not left out
    max_cells: i32, // the most cells of a row in it
    block_inside: bool,
    any_block: bool,
    data_hints: bool,
    video: bool,
    data_table_inside: bool,
    reached: bool, // an element the pass went through (not inside a left-out one)
}

struct Attempt {
    content: String,
    text_length: usize,
}

/// What the page says about its article: JSON-LD first, then the meta tags.
#[derive(Default)]
struct Metadata {
    title: Option<String>,
    byline: Option<String>,
    excerpt: Option<String>,
    site_name: Option<String>,
    published_time: Option<String>,
    image: Option<String>,
}

struct Extractor<'d> {
    doc: &'d Document,
    src: &'d str,
    nodes: &'d [NodeData],
    count: usize,
    class: Vec<Option<String>>,
    id: Vec<Option<String>>,
    attributes: Vec<u8>,
    table_hints: Vec<u8>,
    ancestors: Vec<u8>,
    matches: Vec<u8>,
    weights: Vec<i32>,
    metadata: Metadata,
    data_tables: Vec<bool>,
    page_byline: Option<String>, // the byline found in the page by the first attempt that found one
}

fn is_element(doc: &Document, n: &NodeData) -> bool {
    if n.key >= 0 {
        let t = Tag(n.key as u16);
        t != Tag::COMMENT && t != Tag::DOCTYPE && t != Tag::XML_DECLARATION
    } else if n.custom != NO_CUSTOM {
        let name = &doc.custom_names[n.custom as usize];
        !name.is_empty() && !name.starts_with(['!', '?'])
    } else {
        false
    }
}

fn open_end(n: &NodeData) -> usize {
    if n.inner_start > 0 && n.inner_end > 0 {
        n.inner_start as usize - 1
    } else {
        n.end as usize
    }
}

fn is_container(n: &NodeData) -> bool {
    n.inner_start > 0 && n.inner_end > 0
}

impl<'d> Extractor<'d> {
    fn new(doc: &'d Document) -> Self {
        let count = doc.nodes.len();
        let mut e = Extractor {
            doc,
            src: doc.source.as_str(),
            nodes: &doc.nodes,
            count,
            class: vec![None; count],
            id: vec![None; count],
            attributes: vec![0; count],
            table_hints: vec![0; count],
            ancestors: vec![0; count],
            matches: vec![0; count],
            weights: vec![0; count],
            metadata: Metadata::default(),
            data_tables: Vec::new(),
            page_byline: None,
        };
        e.read_attributes();
        e
    }

    fn key(&self, i: usize) -> i32 {
        self.nodes[i].key as i32
    }

    fn parent(&self, i: usize) -> i32 {
        self.nodes[i].parent
    }

    fn text(&self, i: usize) -> String {
        self.doc.node(i).text().into_owned()
    }

    /// Whether the markup of the element is short: `End - Start` in UTF-16 code units, as .NET counts it.
    fn is_short(&self, i: usize) -> bool {
        short_span(markup(self.src, &self.nodes[i]))
    }

    fn run(mut self) -> Option<Article> {
        self.metadata = self.read_metadata();
        let title = match self.metadata.title.clone() {
            Some(t) => Some(t),
            None => self.article_title(),
        };

        let mut best: Option<Attempt> = None;
        let mut flags = FLAG_STRIP_UNLIKELYS | FLAG_WEIGHT_CLASSES | FLAG_CLEAN_CONDITIONALLY;
        loop {
            let attempt = self.grab(flags, title.as_deref());
            let length = attempt.text_length;
            if best.as_ref().map_or(true, |b| length > b.text_length) {
                best = Some(attempt);
            }
            if length >= CHAR_THRESHOLD {
                break;
            }
            if flags & FLAG_STRIP_UNLIKELYS != 0 {
                flags &= !FLAG_STRIP_UNLIKELYS;
            } else if flags & FLAG_WEIGHT_CLASSES != 0 {
                flags &= !FLAG_WEIGHT_CLASSES;
            } else if flags & FLAG_CLEAN_CONDITIONALLY != 0 {
                flags &= !FLAG_CLEAN_CONDITIONALLY;
            } else {
                break;
            }
        }

        let best = best?;
        if best.text_length == 0 {
            return None;
        }

        let mut excerpt = self.metadata.excerpt.take();
        if excerpt.as_deref().map_or(true, |e| e.trim().is_empty()) {
            excerpt = Document::parse(best.content.as_str())
                .find(by(Tag::P))
                .map(|p| p.text().into_owned());
        }

        let metadata = std::mem::take(&mut self.metadata);
        Some(Article {
            title: null_if_empty(title),
            byline: null_if_empty(metadata.byline.or(self.page_byline.take())),
            excerpt: null_if_empty(excerpt),
            site_name: null_if_empty(metadata.site_name),
            published_time: null_if_empty(metadata.published_time),
            image: null_if_empty(metadata.image),
            language: null_if_empty(self.language()),
            content: best.content,
            page_url: (!self.doc.url.is_empty()).then(|| self.doc.url.clone()),
            text: OnceLock::new(),
        })
    }

    fn grab(&mut self, flags: u8, title: Option<&str>) -> Attempt {
        let excluded = self.exclude(flags, title);
        let stats = self.count_text(&excluded);

        let (top, score, initialized) = self.top_candidate(flags, &stats);
        let siblings = match top {
            Some(top) => self.siblings(top, &stats, &score, &initialized),
            None => self.fallback(&stats),
        };

        let clean = self.clean(flags, &excluded, &stats);

        let mut capacity = 0;
        for &s in &siblings {
            capacity += (self.nodes[s].end - self.nodes[s].start + 1) as usize;
        }

        // Readability's renames: a div with no blocks in it is a paragraph, an h1 in the article an h2, and a part of
        // the article that is not a common block (a td, a form, a span) a div.
        let mut renames: Vec<Option<&'static str>> = vec![None; self.count];
        for i in 0..self.count {
            let s = &stats[i];
            if !s.reached {
                continue;
            }
            let key = self.key(i);
            if key == k(Tag::DIV) && !s.any_block {
                renames[i] = Some("p");
            } else if key == k(Tag::H1) {
                renames[i] = Some("h2");
            }
        }
        for &s in &siblings {
            let key = self.key(s);
            let common = [
                Tag::DIV,
                Tag::ARTICLE,
                Tag::SECTION,
                Tag::P,
                Tag::OL,
                Tag::UL,
                Tag::PRE,
                Tag::BLOCKQUOTE,
                Tag::TABLE,
                Tag::FIGURE,
                Tag::MAIN,
                Tag::H1,
                Tag::H2,
                Tag::H3,
                Tag::H4,
                Tag::H5,
                Tag::H6,
                Tag::BODY,
                Tag::HTML,
            ]
            .iter()
            .any(|&t| key == k(t));
            if !common {
                renames[s] = Some("div");
            }
        }

        let mut writer = Writer::new(self.doc, &CONTENT_POLICY, capacity / 2);
        for &s in &siblings {
            if clean[s] {
                continue;
            }
            let n = &self.nodes[s];
            writer.write(
                s,
                n.start as usize,
                n.end as usize,
                Some(clean.as_slice()),
                Some(renames.as_slice()),
            );
        }
        let content = writer.finish();
        let text_length = len16(&html_to_text(&content));
        Attempt {
            content,
            text_length,
        }
    }

    // ----- the attributes -----

    fn read_attributes(&mut self) {
        let src = self.src;
        let mut seen: FxHashMap<String, (u8, u8, i32)> = FxHashMap::default();
        for i in 0..self.count {
            let node = &self.nodes[i];
            let parent = node.parent;
            let mut inherited = if parent >= 0 {
                self.ancestors[parent as usize]
            } else {
                0
            };
            let pk = if parent >= 0 {
                self.nodes[parent as usize].key as i32
            } else {
                -1
            };
            if pk == k(Tag::TABLE) {
                inherited |= IN_TABLE;
            }
            if pk == k(Tag::CODE) || pk == k(Tag::PRE) {
                inherited |= IN_CODE;
            }
            if pk == k(Tag::FIGURE) {
                inherited |= IN_FIGURE;
            }
            self.ancestors[i] = inherited;

            if !is_element(self.doc, node) {
                continue;
            }

            let mut scanner = Scanner::new(src, node.start as usize, open_end(node));
            let mut flags = 0u8;
            let (mut modal, mut dialog) = (false, false);
            while let Some((name, value)) = scanner.next() {
                let raw = value.unwrap_or("");
                let is = |n: &str| name.eq_ignore_ascii_case(n);
                if is("class") {
                    if self.class[i].is_none() {
                        self.class[i] = Some(decode(raw, true).into_owned());
                    }
                } else if is("id") {
                    if self.id[i].is_none() {
                        self.id[i] = Some(decode(raw, true).into_owned());
                    }
                } else if is("hidden") {
                    flags |= HIDDEN;
                } else if is("aria-hidden") {
                    if raw.trim().eq_ignore_ascii_case("true") {
                        flags |= HIDDEN;
                    }
                } else if is("style") {
                    if hidden_style(&decode(raw, true)) {
                        flags |= HIDDEN;
                    }
                } else if is("role") {
                    let role = raw.trim();
                    if UNLIKELY_ROLES.iter().any(|r| role.eq_ignore_ascii_case(r)) {
                        flags |= UNLIKELY_ROLE;
                    }
                    if role.eq_ignore_ascii_case("presentation") {
                        flags |= PRESENTATION;
                    }
                    if role.eq_ignore_ascii_case("dialog") {
                        dialog = true;
                    }
                } else if is("aria-modal") {
                    modal = raw.trim().eq_ignore_ascii_case("true");
                } else if is("summary") {
                    if !raw.trim().is_empty() {
                        self.table_hints[i] |= HAS_SUMMARY;
                    }
                } else if is("datatable") {
                    if raw.trim() == "0" {
                        self.table_hints[i] |= NOT_DATA_TABLE;
                    }
                } else if is("rel") {
                    if raw.trim().eq_ignore_ascii_case("author") {
                        flags |= AUTHOR_MARK;
                    }
                } else if is("itemprop") {
                    if index_fold(raw.as_bytes(), b"author").is_some() {
                        flags |= AUTHOR_MARK;
                    }
                    if index_fold(raw.as_bytes(), b"name").is_some() {
                        flags |= ITEMPROP_NAME;
                    }
                } else if is("href") && raw.trim_start().starts_with('#') {
                    flags |= HASH_LINK;
                }
            }
            if modal && dialog {
                flags |= MODAL_DIALOG;
            }
            self.attributes[i] = flags;

            // Readability's patterns on the class and id, read once for each value: a page uses the same few
            // classes again and again. A word of the patterns holds no space, so none is found across the space
            // that joins the class and the id in Readability's match string.
            let (mut lists, mut found, mut weight) = (0u8, 0u8, 0i32);
            for v in [&self.class[i], &self.id[i]].into_iter().flatten() {
                if v.is_empty() {
                    continue;
                }
                let info = match seen.get(v.as_str()) {
                    Some(&info) => info,
                    None => {
                        let info = value_info(v);
                        seen.insert(v.clone(), info);
                        info
                    }
                };
                lists |= info.0;
                found |= info.1;
                weight += info.2;
            }
            if lists & (L_UNLIKELY | L_MAYBE) == L_UNLIKELY {
                found |= M_UNLIKELY;
            }
            if lists & L_BYLINE != 0 {
                found |= M_BYLINE;
            }
            self.matches[i] = found;
            self.weights[i] = weight;
        }
    }

    fn class_weight(&self, i: usize, flags: u8) -> i32 {
        if flags & FLAG_WEIGHT_CLASSES == 0 {
            0
        } else {
            self.weights[i]
        }
    }

    // ----- what is left out -----

    /// The tags left out of this attempt, with what is inside them.
    fn exclude(&mut self, flags: u8, title: Option<&str>) -> Vec<bool> {
        let count = self.count;
        let mut excluded = vec![false; count];
        let strip = flags & FLAG_STRIP_UNLIKELYS != 0;
        let mut look_for_byline = self.metadata.byline.is_none() && self.page_byline.is_none();
        let mut look_for_title = title.is_some_and(|t| !t.is_empty());

        for i in 0..count {
            let node = &self.nodes[i];
            let parent = node.parent;
            if parent >= 0 && excluded[parent as usize] || !is_element(self.doc, node) {
                excluded[i] = true;
                continue;
            }

            let key = node.key as i32;
            if key >= 0 && REMOVED_TAGS[key as usize] || self.attributes[i] & HIDDEN != 0 {
                excluded[i] = true;
                continue;
            }
            if self.attributes[i] & MODAL_DIALOG != 0 {
                excluded[i] = true;
                continue;
            }
            if key == k(Tag::HTML) || key == k(Tag::HEAD) {
                continue;
            }

            if look_for_byline
                && self.is_short(i)
                && (self.attributes[i] & AUTHOR_MARK != 0 || self.matches[i] & M_BYLINE != 0)
            {
                // Readability measures textContent with its whitespace, only trimmed: a block laid out over many
                // indented lines is no byline
                let raw_length = raw_text_length(self.doc, i);
                let mut text = if raw_length > 0 && raw_length < 100 {
                    self.text(i)
                } else {
                    String::new()
                };
                if !text.is_empty() {
                    // a part of it marked as the name is the more exact byline
                    let end = self.nodes[i].end;
                    let mut kk = i + 1;
                    while kk < count && self.nodes[kk].start <= end {
                        if self.attributes[kk] & ITEMPROP_NAME != 0 {
                            let name = self.text(kk);
                            if !name.is_empty() {
                                text = name;
                                break;
                            }
                        }
                        kk += 1;
                    }
                    self.page_byline = Some(text); // found once: Readability keeps it for the next attempts
                    look_for_byline = false;
                    excluded[i] = true;
                    continue;
                }
            }

            if look_for_title && (key == k(Tag::H1) || key == k(Tag::H2)) && self.is_short(i) {
                let heading = self.text(i);
                if !heading.is_empty() && text_similarity(title.unwrap_or(""), &heading) > 0.75 {
                    look_for_title = false;
                    excluded[i] = true;
                    continue;
                }
            }

            if strip && key != k(Tag::BODY) {
                if self.attributes[i] & UNLIKELY_ROLE != 0 {
                    excluded[i] = true;
                    continue;
                }
                if key != k(Tag::A)
                    && self.ancestors[i] & (IN_TABLE | IN_CODE) == 0
                    && self.matches[i] & M_UNLIKELY != 0
                {
                    excluded[i] = true;
                    continue;
                }
            }
        }
        excluded
    }

    // ----- the text -----

    /// The text of every element that is not left out, counted in one pass: each piece of text between two tags
    /// belongs to the innermost element open there, and then to all its ancestors.
    fn count_text(&self, excluded: &[bool]) -> Vec<Stats> {
        let count = self.count;
        let nodes = self.nodes;
        let src = self.src;
        let mut stats = vec![Stats::default(); count];
        let mut stack: Vec<usize> = Vec::with_capacity(64);
        let mut pos = 0usize;

        let mut i = 0;
        while i < count {
            let node = &nodes[i];
            let tag_start = node.start as usize;

            while let Some(&open) = stack.last() {
                if nodes[open].end as usize >= tag_start {
                    break;
                }
                stack.pop();
                let open_node = &nodes[open];
                gap(src, pos, open_node.inner_end as usize + 1, &mut stats[open]);
                pos = pos.max(open_node.end as usize + 1);
            }
            if let Some(&open) = stack.last() {
                gap(src, pos, tag_start, &mut stats[open]);
            }

            let container = is_container(node);
            pos = if container {
                node.inner_start as usize
            } else {
                node.end as usize + 1
            };

            if excluded[i] {
                let key = node.key as i32;
                if let Some(&owner) = stack.last() {
                    if is_element(self.doc, node) && key >= 0 {
                        let o = &mut stats[owner];
                        if key == k(Tag::INPUT)
                            || key == k(Tag::SELECT)
                            || key == k(Tag::TEXTAREA)
                            || key == k(Tag::BUTTON)
                        {
                            o.input += 1;
                        } else if key == k(Tag::IFRAME)
                            || key == k(Tag::OBJECT)
                            || key == k(Tag::EMBED)
                        {
                            if is_video(src, node) {
                                o.video = true;
                            } else {
                                o.embed += 1;
                            }
                        }
                    }
                }

                let node_end = node.end;
                pos = pos.max(node_end as usize + 1);
                while i + 1 < count && nodes[i + 1].start <= node_end {
                    i += 1;
                }
                i += 1;
                continue;
            }

            stats[i].reached = true;
            if container && !(node.key >= 0 && TABLES.void_tags[node.key as usize]) {
                stack.push(i);
            }
            i += 1;
        }

        while let Some(open) = stack.pop() {
            let open_node = &nodes[open];
            gap(src, pos, open_node.inner_end as usize + 1, &mut stats[open]);
            pos = pos.max(open_node.end as usize + 1);
        }

        // From the last tag to the first: every element is done before its parent.
        for i in (0..count).rev() {
            if !stats[i].reached {
                continue;
            }
            let node = &nodes[i];
            let key = node.key as i32;
            let mut s = stats[i];
            s.text += s.own;
            s.inline_text += s.own;
            s.all_words += s.words;
            if key == k(Tag::A) {
                s.link = if self.attributes[i] & HASH_LINK != 0 {
                    (s.text as f64 * 0.3) as i32
                } else {
                    s.text
                };
            }
            stats[i] = s;

            let parent = node.parent;
            if parent < 0 || !stats[parent as usize].reached {
                continue;
            }

            let is = |t: Tag| key == k(t);
            let data_table = is(Tag::TABLE) && self.is_data_table(i, &s);
            let p = &mut stats[parent as usize];
            p.text += s.text;
            p.all_words += s.all_words;
            p.commas += s.commas;
            p.link += s.link;
            p.p += s.p + i32::from(is(Tag::P));
            p.img += s.img + i32::from(is(Tag::IMG));
            p.li += s.li + i32::from(is(Tag::LI));
            p.input += s.input;
            p.embed += s.embed;
            p.tr += s.tr + i32::from(is(Tag::TR));
            p.td += s.td + i32::from(is(Tag::TD));
            p.th += s.th + i32::from(is(Tag::TH));
            p.tables += s.tables + i32::from(is(Tag::TABLE));
            p.data_hints |= s.data_hints
                || is(Tag::THEAD)
                || is(Tag::TFOOT)
                || is(Tag::COLGROUP)
                || is(Tag::COL)
                || is(Tag::TH)
                || is(Tag::CAPTION) && s.text > 0;
            p.heading_text += s.heading_text + if is_heading(key) { s.text } else { 0 };
            p.list_text += if is(Tag::UL) || is(Tag::OL) {
                s.text
            } else {
                s.list_text
            };
            p.textish_text += s.textish_text
                + if key >= 0 && TEXTISH_TAGS[key as usize] {
                    s.text
                } else {
                    0
                };
            p.video |= s.video;
            p.elements += 1;
            p.max_cells = p.max_cells.max(if is(Tag::TR) {
                s.td + s.th
            } else {
                s.max_cells
            });
            p.data_table_inside |= s.data_table_inside || data_table;

            let block = key >= 0 && BLOCK_TAGS[key as usize];
            p.block_inside |= s.block_inside || key >= 0 && DIV_TO_P_TAGS[key as usize];
            p.any_block |= s.any_block
                || key >= 0 && (BLOCK_TAGS[key as usize] || DIV_TO_P_TAGS[key as usize]);
            if !block {
                p.inline_text += s.inline_text;
                p.inline_commas += s.inline_commas;
                p.inline_link += if is(Tag::A) { s.link } else { s.inline_link };
            }
        }
        stats
    }

    // ----- the candidates -----

    fn top_candidate(&self, flags: u8, stats: &[Stats]) -> (Option<usize>, Vec<f64>, Vec<bool>) {
        let count = self.count;
        let mut score = vec![0f64; count];
        let mut initialized = vec![false; count];
        let mut merged = vec![false; count];

        for i in 0..count {
            let s = &stats[i];
            if !s.reached || merged[i] {
                continue;
            }
            let node = &self.nodes[i];
            let key = node.key as i32;
            let mut paragraph = [
                Tag::P,
                Tag::PRE,
                Tag::TD,
                Tag::SECTION,
                Tag::H2,
                Tag::H3,
                Tag::H4,
                Tag::H5,
                Tag::H6,
            ]
            .iter()
            .any(|&t| key == k(t))
                || key == k(Tag::DIV) && !s.block_inside;

            // A div with only a <p> in it and no text of its own is that paragraph (Readability puts the p in its
            // place).
            if key == k(Tag::DIV) && s.elements == 1 && s.words == 0 && link_density(s) < 0.25 {
                if let Some(only) = self.only_child(i, stats) {
                    if self.key(only) == k(Tag::P) {
                        merged[only] = true;
                        paragraph = true;
                    }
                }
            }

            if paragraph {
                if s.text >= 25 && node.parent >= 0 {
                    let points = 1 + s.commas + 1 + (s.text / 100).min(3);
                    self.score(
                        node.parent as usize,
                        points,
                        flags,
                        &mut score,
                        &mut initialized,
                    );
                }
            } else if key == k(Tag::DIV) && s.inline_text >= 25 {
                // the loose text of a div with blocks in it: Readability puts it in a <p> of its own
                let points = 1 + s.inline_commas + 1 + (s.inline_text / 100).min(3);
                self.score(i, points, flags, &mut score, &mut initialized);
            }
        }

        // the points of an element are lowered by the share of the text of its links
        let mut candidates = Vec::new();
        for i in 0..count {
            if !initialized[i] {
                continue;
            }
            score[i] *= 1.0 - link_density(&stats[i]);
            candidates.push(i);
        }
        if candidates.is_empty() {
            return (None, score, initialized);
        }

        candidates.sort_by(|&a, &b| compare_f64(score[b], score[a]).then(a.cmp(&b)));
        let mut top = candidates[0];
        if self.is_body(top) {
            return (None, score, initialized);
        }

        // When three of the other good candidates are inside one ancestor of the best one, that ancestor is the
        // article.
        let mut alternatives = Vec::new();
        for &c in candidates.iter().take(TOP_CANDIDATES).skip(1) {
            if score[c] / score[top] >= 0.75 {
                alternatives.push(c);
            }
        }
        if alternatives.len() >= 3 {
            let mut ancestor = self.parent(top);
            while ancestor >= 0 && !self.is_body(ancestor as usize) {
                let a = ancestor as usize;
                let inside = alternatives
                    .iter()
                    .filter(|&&x| self.is_ancestor(a, x))
                    .count();
                if inside >= 3 {
                    top = a;
                    break;
                }
                ancestor = self.parent(a);
            }
        }
        if !initialized[top] {
            self.initialize(top, flags, &mut score, &mut initialized);
        }

        // Up the tree while the parent has more points; an ancestor with much less ends the search.
        let mut parent_of_top = self.parent(top);
        let mut last_score = score[top];
        let threshold = last_score / 3.0;
        while parent_of_top >= 0 && !self.is_body(parent_of_top as usize) {
            let p = parent_of_top as usize;
            if !initialized[p] {
                parent_of_top = self.parent(p);
                continue;
            }
            let parent_score = score[p];
            if parent_score < threshold {
                break;
            }
            if parent_score > last_score {
                top = p;
                break;
            }
            last_score = parent_score;
            parent_of_top = self.parent(p);
        }

        // An only child is its parent's content.
        loop {
            let parent = self.parent(top);
            if parent < 0 || self.is_body(parent as usize) || stats[parent as usize].elements != 1 {
                break;
            }
            top = parent as usize;
        }
        if !initialized[top] {
            self.initialize(top, flags, &mut score, &mut initialized);
        }
        (Some(top), score, initialized)
    }

    fn score(
        &self,
        start: usize,
        points: i32,
        flags: u8,
        score: &mut [f64],
        initialized: &mut [bool],
    ) {
        let mut ancestor = start as i32;
        let mut level = 0;
        while level < 5 && ancestor >= 0 {
            let a = ancestor as usize;
            // Readability skips the root element: its parent is the document
            if self.key(a) != k(Tag::HTML) {
                if !initialized[a] {
                    self.initialize(a, flags, score, initialized);
                }
                let divider = match level {
                    0 => 1.0,
                    1 => 2.0,
                    _ => (level * 3) as f64,
                };
                score[a] += points as f64 / divider;
            }
            level += 1;
            ancestor = self.parent(a);
        }
    }

    fn initialize(&self, i: usize, flags: u8, score: &mut [f64], initialized: &mut [bool]) {
        initialized[i] = true;
        let key = self.key(i);
        let is = |tags: &[Tag]| tags.iter().any(|&t| key == k(t));
        score[i] = if key == k(Tag::DIV) {
            5.0
        } else if is(&[Tag::PRE, Tag::TD, Tag::BLOCKQUOTE]) {
            3.0
        } else if is(&[
            Tag::ADDRESS,
            Tag::OL,
            Tag::UL,
            Tag::DL,
            Tag::DD,
            Tag::DT,
            Tag::LI,
            Tag::FORM,
        ]) {
            -3.0
        } else if is(&[
            Tag::H1,
            Tag::H2,
            Tag::H3,
            Tag::H4,
            Tag::H5,
            Tag::H6,
            Tag::TH,
        ]) {
            -5.0
        } else {
            0.0
        };
        score[i] += self.class_weight(i, flags) as f64;
    }

    fn is_body(&self, i: usize) -> bool {
        let key = self.key(i);
        key == k(Tag::BODY) || key == k(Tag::HTML)
    }

    fn is_ancestor(&self, ancestor: usize, i: usize) -> bool {
        let mut p = self.parent(i);
        while p >= 0 {
            if p as usize == ancestor {
                return true;
            }
            p = self.parent(p as usize);
        }
        false
    }

    fn only_child(&self, parent: usize, stats: &[Stats]) -> Option<usize> {
        let end = self.nodes[parent].end;
        let mut i = parent + 1;
        while i < self.count && self.nodes[i].start <= end {
            if self.nodes[i].parent == parent as i32 && stats[i].reached {
                return Some(i);
            }
            i += 1;
        }
        None
    }

    /// The elements of an element (of the page with -1), in order, that are not left out.
    fn children(&self, parent: i32, stats: &[Stats]) -> Vec<usize> {
        let mut children = Vec::new();
        let end = if parent >= 0 {
            self.nodes[parent as usize].end
        } else {
            i32::MAX
        };
        let mut i = (parent + 1) as usize;
        while i < self.count {
            let node = &self.nodes[i];
            if node.start > end {
                break;
            }
            if node.parent == parent && stats[i].reached {
                children.push(i);
            }
            i += 1;
        }
        children
    }

    /// The best one and those of its siblings that are good enough.
    fn siblings(
        &self,
        top: usize,
        stats: &[Stats],
        score: &[f64],
        initialized: &[bool],
    ) -> Vec<usize> {
        let parent = self.parent(top);
        if parent < 0 {
            return vec![top];
        }

        let mut result = Vec::new();
        let t = score[top] * 0.2;
        let threshold = if t > 10.0 || t.is_nan() { t } else { 10.0 };
        let top_class = self.class[top].as_deref();

        for sibling in self.children(parent, stats) {
            if sibling == top {
                result.push(sibling);
                continue;
            }

            let mut bonus = 0.0;
            if let Some(c) = top_class {
                if !c.is_empty() && self.class[sibling].as_deref() == Some(c) {
                    bonus += score[top] * 0.2;
                }
            }

            if initialized[sibling] && score[sibling] + bonus >= threshold {
                result.push(sibling);
            } else if self.key(sibling) == k(Tag::P) {
                let s = &stats[sibling];
                let density = link_density(s);
                if s.text > 80 && density < 0.25 {
                    result.push(sibling);
                } else if s.text < 80 && s.text > 0 && density == 0.0 {
                    let text = self.text(sibling);
                    if text.contains(". ") || text.ends_with('.') {
                        result.push(sibling);
                    }
                }
            }
        }
        result
    }

    /// No candidate: the body is the article (or the whole page, when it has no body).
    fn fallback(&self, stats: &[Stats]) -> Vec<usize> {
        for i in 0..self.count {
            if self.key(i) == k(Tag::BODY) && stats[i].reached {
                return vec![i];
            }
        }
        self.children(-1, stats)
    }

    // ----- cleaning the article -----

    /// The parts of the article that are left out of it: lists of links, forms, share buttons and the like.
    fn clean(&mut self, flags: u8, excluded: &[bool], stats: &[Stats]) -> Vec<bool> {
        let mut clean = excluded.to_vec();
        let conditionally = flags & FLAG_CLEAN_CONDITIONALLY != 0;

        let mut data_tables = vec![false; self.count];
        for i in 0..self.count {
            if stats[i].reached && self.key(i) == k(Tag::TABLE) {
                data_tables[i] = self.is_data_table(i, &stats[i]);
            }
        }
        self.data_tables = data_tables;

        for i in 0..self.count {
            let s = &stats[i];
            if !s.reached || clean[i] {
                continue;
            }
            let parent = self.parent(i);
            if parent >= 0 && clean[parent as usize] {
                clean[i] = true;
                continue;
            }

            let key = self.key(i);

            // headings that look like the parts of a page around the article
            if (key == k(Tag::H1) || key == k(Tag::H2)) && self.class_weight(i, flags) < 0 {
                clean[i] = true;
                continue;
            }

            if s.text < 500 && self.matches[i] & M_SHARE != 0 {
                clean[i] = true;
                continue;
            }

            // what Readability's _clean removes from the article
            if key == k(Tag::ASIDE) || key == k(Tag::FOOTER) {
                clean[i] = true;
                continue;
            }

            // an empty paragraph
            if (key == k(Tag::P) || key == k(Tag::DIV) && !s.any_block)
                && s.all_words == 0
                && s.img == 0
                && s.embed == 0
                && !s.video
            {
                clean[i] = true;
                continue;
            }

            if conditionally
                && [Tag::FORM, Tag::FIELDSET, Tag::TABLE, Tag::UL, Tag::DIV]
                    .iter()
                    .any(|&t| key == k(t))
            {
                clean[i] = self.should_clean(i, key, flags, s);
            }
        }
        clean
    }

    /// Readability's _cleanConditionally: whether an element of the article is more likely not a part of it.
    fn should_clean(&self, i: usize, key: i32, flags: u8, s: &Stats) -> bool {
        let is_list = key == k(Tag::UL)
            || key == k(Tag::OL)
            || s.text > 0 && s.list_text as f64 / s.text as f64 > 0.9;

        if key == k(Tag::TABLE) && self.data_tables[i] {
            return false;
        }
        if self.ancestors[i] & IN_TABLE != 0 && self.in_data_table(i) {
            return false;
        }
        if self.ancestors[i] & IN_CODE != 0 {
            return false;
        }
        if s.data_table_inside {
            return false;
        }

        let weight = self.class_weight(i, flags);
        if weight < 0 {
            return true;
        }
        if s.commas >= 10 {
            return false;
        }
        if s.video {
            return false;
        }

        if s.text < 40 && self.is_short(i) {
            let text = self.text(i);
            if ad_words(&text) || loading_words(&text) {
                return true;
            }
        }

        let (p, img, li, input, embed) = (s.p, s.img, s.li - 100, s.input, s.embed);
        let link_density = link_density(s);
        let heading_density = if s.text == 0 {
            0.0
        } else {
            s.heading_text as f64 / s.text as f64
        };
        let text_density = if s.text == 0 {
            0.0
        } else {
            s.textish_text as f64 / s.text as f64
        };
        let in_figure = self.ancestors[i] & IN_FIGURE != 0;

        let remove = (!in_figure && img > 1 && (p as f64 / img as f64) < 0.5)
            || (!is_list && li > p)
            || (input > p / 3)
            || (!is_list
                && !in_figure
                && heading_density < 0.9
                && s.text < 25
                && (img == 0 || img > 2)
                && link_density > 0.0)
            || (!is_list && weight < 25 && link_density > 0.2)
            || (weight >= 25 && link_density > 0.5)
            || (embed == 1 && s.text < 75 || embed > 1)
            || (img == 0 && text_density == 0.0);

        // a list of images stays: every item holds one image
        if remove && is_list && s.li == img && img > 0 {
            return false;
        }
        remove
    }

    /// Readability's _markDataTables: a table of data, not of the layout of the page.
    fn is_data_table(&self, i: usize, s: &Stats) -> bool {
        if self.attributes[i] & PRESENTATION != 0 || self.table_hints[i] & NOT_DATA_TABLE != 0 {
            return false;
        }
        if self.table_hints[i] & HAS_SUMMARY != 0 || s.data_hints {
            return true;
        }
        if s.tables > 0 {
            return false; // a table with tables in it is the layout of a page
        }
        let (rows, columns) = (s.tr, s.max_cells);
        if rows == 1 || columns == 1 {
            return false;
        }
        if rows >= 10 || columns > 4 {
            return true;
        }
        rows * columns > 10
    }

    fn in_data_table(&self, i: usize) -> bool {
        let mut p = self.parent(i);
        while p >= 0 {
            if self.data_tables[p as usize] {
                return true;
            }
            p = self.parent(p as usize);
        }
        false
    }

    fn language(&self) -> Option<String> {
        (0..self.count)
            .find(|&i| self.key(i) == k(Tag::HTML))
            .map(|i| self.doc.node(i).attr("lang").trim().to_string())
    }

    // ----- the metadata -----

    fn read_metadata(&self) -> Metadata {
        let json_ld = self.read_json_ld();
        let mut values: HashMap<String, String> = HashMap::new();
        let src = self.src;

        for i in 0..self.count {
            let node = &self.nodes[i];
            if node.key as i32 != k(Tag::META) {
                continue;
            }
            let (mut name, mut property, mut content): (
                Option<String>,
                Option<String>,
                Option<String>,
            ) = (None, None, None);
            let mut scanner = Scanner::new(src, node.start as usize, open_end(node));
            while let Some((attribute, value)) = scanner.next() {
                let Some(value) = value else { continue };
                let slot = if attribute.eq_ignore_ascii_case("name") {
                    &mut name
                } else if attribute.eq_ignore_ascii_case("property") {
                    &mut property
                } else if attribute.eq_ignore_ascii_case("content") {
                    &mut content
                } else {
                    continue;
                };
                if slot.is_none() {
                    *slot = Some(decode(value, true).into_owned());
                }
            }
            let Some(content) = content.filter(|c| !c.trim().is_empty()) else {
                continue;
            };
            let content = content.trim();

            let mut matched = false;
            if let Some(property) = &property {
                let mut from = 0;
                while let Some((start, end)) = meta_property(property, from) {
                    let key: String = property[start..end]
                        .chars()
                        .filter(|c| !c.is_whitespace())
                        .map(lower_invariant)
                        .collect();
                    values.insert(key, content.to_string()); // the last one counts, as in Readability
                    matched = true;
                    from = end;
                }
            }
            if !matched {
                if let Some(name) = name.as_deref().filter(|n| meta_name(n)) {
                    let key: String = name
                        .chars()
                        .filter(|c| !c.is_whitespace())
                        .map(lower_invariant)
                        .map(|c| if c == '.' { ':' } else { c })
                        .collect();
                    values.insert(key, content.to_string());
                }
            }
        }

        let get = |keys: &[&str]| -> Option<String> {
            keys.iter()
                .filter_map(|k| values.get(*k))
                .find(|v| !v.trim().is_empty())
                .cloned()
        };

        let mut m = Metadata {
            title: json_ld.title.or_else(|| {
                get(&[
                    "dc:title",
                    "dcterm:title",
                    "og:title",
                    "weibo:article:title",
                    "weibo:webpage:title",
                    "title",
                    "twitter:title",
                    "parsely-title",
                ])
            }),
            byline: json_ld
                .byline
                .or_else(|| get(&["dc:creator", "dcterm:creator", "author", "parsely-author"])),
            excerpt: json_ld.excerpt.or_else(|| {
                get(&[
                    "dc:description",
                    "dcterm:description",
                    "og:description",
                    "weibo:article:description",
                    "weibo:webpage:description",
                    "description",
                    "twitter:description",
                ])
            }),
            site_name: json_ld.site_name.or_else(|| get(&["og:site_name"])),
            published_time: json_ld.published_time.or_else(|| {
                get(&[
                    "article:published_time",
                    "parsely-pub-date",
                    "dc:date",
                    "dcterm:date",
                ])
            }),
            image: json_ld.image.or_else(|| {
                get(&[
                    "og:image",
                    "twitter:image",
                    "twitter:image:src",
                    "og:image:url",
                    "og:image:secure_url",
                ])
            }),
        };

        // article:author is often the address of the author's page, which is no name
        if m.byline.is_none() {
            if let Some(author) = get(&["article:author"]).filter(|a| !a.contains("://")) {
                m.byline = Some(author);
            }
        }

        m.title = tidy(m.title);
        m.byline = tidy(m.byline);
        m.excerpt = tidy(m.excerpt);
        m.site_name = tidy(m.site_name);
        m.published_time = tidy(m.published_time);
        m.image = m
            .image
            .and_then(|image| web_address(self.resolve(image.trim())));
        m
    }

    fn resolve(&self, url: &str) -> String {
        let Some(base) = &self.doc.base else {
            return url.to_string();
        };
        if is_absolute_link(url) {
            return url.to_string();
        }
        resolve(url, base).unwrap_or_else(|| url.to_string())
    }

    /// The metadata of the first item of an article type in the JSON-LD of the page. The blocks are read by the
    /// reader of [`Document::json_ld`] (arrays and "@graph" opened, broken blocks put right where it can be done); the
    /// fields are taken as Readability takes them. {"@id"} references are not followed on purpose: on real pages the
    /// publisher they lead to is the company rather than the site, and the "primaryimage" may be any picture of the
    /// text, while og:site_name and og:image, which come next, are what the site meant.
    fn read_json_ld(&self) -> Metadata {
        let data = self.doc.json_ld();
        for item in data.items() {
            if item.types().iter().any(|t| is_article_type(t)) {
                return self.read_article(item.value());
            }
        }
        Metadata::default()
    }

    fn read_article(&self, article: &JsonValue) -> Metadata {
        let mut m = Metadata::default();

        // strings as written: entities are decoded once, by tidy, as for the meta tags
        let name = json_string(article, "name");
        let headline = json_string(article, "headline");
        m.title = match (name, headline) {
            (Some(name), Some(headline)) if name != headline => {
                // both: the name, unless only the headline is like the title of the page
                let page_title = self.article_title();
                Some(match page_title {
                    Some(t)
                        if text_similarity(&headline, &t) > 0.75
                            && text_similarity(&name, &t) <= 0.75 =>
                    {
                        headline
                    }
                    _ => name,
                })
            }
            (name, headline) => headline.or(name),
        };

        if let Some(author) = article.get("author") {
            m.byline = names(author);
        }
        m.excerpt = json_string(article, "description");
        if let Some(publisher @ JsonValue::Object(_)) = article.get("publisher") {
            m.site_name = json_string(publisher, "name");
        }
        m.published_time = json_string(article, "datePublished");
        if let Some(image) = article.get("image") {
            m.image = image_url(image);
        }
        m
    }

    // ----- the title -----

    fn page_title(&self) -> Option<String> {
        let i = (0..self.count).find(|&i| self.key(i) == k(Tag::TITLE))?;
        let text = self.text(i);
        let t = text.trim();
        (!t.is_empty()).then(|| t.to_string())
    }

    /// Readability's _getArticleTitle: the `<title>` without the name of the site ("Title | Site", "Site: Title"), or
    /// the only `<h1>` when the title is too short or too long.
    fn article_title(&self) -> Option<String> {
        let Some(original) = self.page_title() else {
            return self.heading();
        };

        let mut title = original.clone();
        let mut hierarchical = false;

        if has_separator(&title, SEPARATORS) {
            hierarchical = has_separator(&title, HIERARCHICAL);
            // before the last separator; if that is too short, after the first one
            title = before_last_separator(&original);
            if word_count(&title) < 3 {
                title = after_first_separator(&original);
            }
        } else if title.contains(": ") {
            let trimmed = title.trim();
            let heading = (0..self.count).any(|i| {
                let key = self.key(i);
                (key == k(Tag::H1) || key == k(Tag::H2)) && self.text(i).trim() == trimmed
            });
            if !heading {
                let last = original.rfind(':').unwrap_or(0);
                title = original[last + 1..].to_string();
                let first = original.find(':').unwrap_or(0);
                if word_count(&title) < 3 {
                    title = original[first + 1..].to_string();
                } else if word_count(&original[..first]) > 5 {
                    title = original.clone();
                }
            }
        } else {
            let length = len16(&title);
            if !(15..=150).contains(&length) {
                if let Some(h1) = self.heading() {
                    title = h1;
                }
            }
        }

        title = collapse_spaces(title.trim());
        let words = word_count(&title);
        if words <= 4
            && (!hierarchical
                || words as isize != word_count(&remove_separators(&original)) as isize - 1)
        {
            title = original;
        }
        Some(title)
    }

    /// The text of the only `<h1>` of the page; None when it has none or more than one.
    fn heading(&self) -> Option<String> {
        let mut found: Option<String> = None;
        for i in 0..self.count {
            if self.key(i) != k(Tag::H1) {
                continue;
            }
            if found.is_some() {
                return None;
            }
            found = Some(self.text(i));
        }
        let found = found?;
        let t = found.trim();
        (!t.is_empty()).then(|| t.to_string())
    }
}

// ----- IsProbablyReadable -----

/// Readability's isProbablyReaderable: enough shown paragraphs of text outside the parts that look like sidebars.
fn probably_readable(doc: &Document, min_content_length: usize, min_score: f64) -> bool {
    let nodes = &doc.nodes;
    let count = nodes.len();
    let mut with_br = vec![false; count];
    for n in nodes.iter() {
        if n.key as i32 == k(Tag::BR)
            && n.parent >= 0
            && nodes[n.parent as usize].key as i32 == k(Tag::DIV)
        {
            with_br[n.parent as usize] = true;
        }
    }

    let mut score = 0.0;
    // The text of each candidate is read from its own markup: paragraphs nested in each other would read the same
    // text again and again. Past this many chars read the page counts as not readable.
    let mut budget: i64 = 4 * len16(&doc.source) as i64 + 65536;
    for i in 0..count {
        let node = &nodes[i];
        let key = node.key as i32;
        if !(key == k(Tag::P) || key == k(Tag::PRE) || key == k(Tag::ARTICLE) || with_br[i]) {
            continue;
        }

        let tag = doc.node(i);
        if has_attribute(doc, node, "hidden") {
            continue;
        }
        if tag.attr("aria-hidden").trim().eq_ignore_ascii_case("true")
            && !tag.attr("class").contains("fallback-image")
        {
            continue;
        }
        if hidden_style(&tag.attr("style")) {
            continue;
        }

        let m = format!("{} {}", tag.attr("class"), tag.attr("id"));
        let f = fold(&m);
        if lists_in(&f) & (L_UNLIKELY | L_MAYBE) == L_UNLIKELY {
            continue;
        }

        if key == k(Tag::P) {
            let mut in_item = false;
            let mut a = node.parent;
            while a >= 0 && !in_item {
                in_item = nodes[a as usize].key as i32 == k(Tag::LI);
                a = nodes[a as usize].parent;
            }
            if in_item {
                continue;
            }
        }

        // textContent.trim(): the whitespace inside counts
        budget -= len16(markup(&doc.source, node)) as i64 - 1;
        if budget < 0 {
            return false;
        }
        let length = raw_text_length(doc, i);
        if length < min_content_length {
            continue;
        }

        score += ((length - min_content_length) as f64).sqrt();
        if score > min_score {
            return true;
        }
    }
    false
}

fn has_attribute(doc: &Document, node: &NodeData, name: &str) -> bool {
    let mut scanner = Scanner::new(&doc.source, node.start as usize, open_end(node));
    while let Some((n, _)) = scanner.next() {
        if n.eq_ignore_ascii_case(name) {
            return true;
        }
    }
    false
}

// ----- the text -----

/// The char of the character reference at `text[i]` ('&') and the index of its last byte; '&' when there is none.
/// A reference counts as one char, as .NET reads its first UTF-16 code unit.
fn decode_at(text: &[u8], i: usize) -> (char, usize) {
    let rest = &text[i + 1..];
    if rest.first() == Some(&b'#') {
        if let Some((n, c)) = match_numeric(rest) {
            return (c, i + n);
        }
    } else if let Some((n, value)) = match_named(rest, false) {
        return (value.chars().next().unwrap_or('&'), i + n);
    }
    ('&', i)
}

/// The length of the text of an element as the DOM's textContent.trim() gives it: every char counts, whitespace too,
/// a character reference as one; scripts, styles and comments give nothing.
fn raw_text_length(doc: &Document, index: usize) -> usize {
    let nodes = &doc.nodes;
    let count = nodes.len();
    let node = &nodes[index];
    if node.inner_start <= 0 || node.inner_end <= 0 {
        return 0;
    }

    let src = doc.source.as_str();
    let end = (node.inner_end as usize + 1).min(src.len());
    let (mut n, mut first, mut last) = (0usize, usize::MAX, 0usize);
    let mut pos = node.inner_start as usize;

    let mut count_text = |text: &str| {
        let b = text.as_bytes();
        let mut i = 0;
        while i < b.len() {
            let c = b[i];
            let (ch, units, next) = if c == b'<' && is_markup_start(b, i) {
                match memchr::memchr(b'>', &b[i + 1..]) {
                    None => return,
                    Some(close) => {
                        i += close + 2;
                        continue;
                    }
                }
            } else if c == b'&' {
                let (ch, last) = decode_at(b, i);
                (ch, 1, last + 1)
            } else if c < 0x80 {
                (c as char, 1, i + 1)
            } else {
                let ch = text[i..].chars().next().unwrap();
                (ch, ch.len_utf16(), i + ch.len_utf8())
            };
            if !ch.is_whitespace() {
                if first == usize::MAX {
                    first = n;
                }
                last = n + units;
            }
            n += units;
            i = next;
        }
    };

    let mut k = index + 1;
    while k < count {
        let child = &nodes[k];
        let child_start = child.start as usize;
        if child_start >= end {
            break;
        }
        if child_start > pos {
            count_text(&src[pos..child_start]);
        }

        let hidden = !is_element(doc, child)
            || [Tag::SCRIPT, Tag::STYLE, Tag::NOSCRIPT, Tag::TEMPLATE]
                .iter()
                .any(|&t| child.key as i32 == k_of(t));
        if hidden {
            pos = pos.max(child.end as usize + 1);
            let child_end = child.end;
            while k + 1 < count && nodes[k + 1].start <= child_end {
                k += 1;
            }
        } else {
            pos = pos.max(if is_container(child) {
                child.inner_start as usize
            } else {
                child.end as usize + 1
            });
        }
        k += 1;
    }
    if end > pos {
        count_text(&src[pos..end]);
    }
    if first == usize::MAX {
        0
    } else {
        last - first
    }
}

const fn k_of(t: Tag) -> i32 {
    k(t)
}

/// Counts the text of `src[from..to)`: whitespace runs as one char, a character reference as one.
fn gap(src: &str, from: usize, to: usize, owner: &mut Stats) {
    let to = to.min(src.len());
    if to <= from {
        return;
    }
    let text = &src[from..to];
    let b = text.as_bytes();
    let (mut length, mut commas, mut words) = (0i32, 0i32, 0i32);
    let mut space = false;
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let (ch, units, next) = if c == b'<' && is_markup_start(b, i) {
            match memchr::memchr(b'>', &b[i + 1..]) {
                None => break,
                Some(close) => {
                    i += close + 2;
                    continue;
                }
            }
        } else if c == b'&' {
            let (ch, last) = decode_at(b, i);
            (ch, 1, last + 1)
        } else if c < 0x80 {
            (c as char, 1, i + 1)
        } else {
            let ch = text[i..].chars().next().unwrap();
            (ch, ch.len_utf16() as i32, i + ch.len_utf8())
        };
        i = next;
        if ch.is_whitespace() {
            if !space {
                length += 1;
            }
            space = true;
            continue;
        }
        space = false;
        length += units;
        words += units;
        if matches!(ch, ',' | '،' | '﹐' | '︐' | '︑' | '⹁' | '⸴' | '⸲' | '，') {
            commas += 1;
        }
    }
    owner.own += length;
    owner.words += words;
    owner.commas += commas;
    owner.inline_commas += commas;
}

fn is_heading(key: i32) -> bool {
    [Tag::H1, Tag::H2, Tag::H3, Tag::H4, Tag::H5, Tag::H6]
        .iter()
        .any(|&t| key == k(t))
}

fn is_video(src: &str, node: &NodeData) -> bool {
    let mut scanner = Scanner::new(src, node.start as usize, open_end(node));
    while let Some((_, value)) = scanner.next() {
        if value.is_some_and(videos) {
            return true;
        }
    }
    if node.key as i32 == k(Tag::OBJECT)
        && node.inner_start > 0
        && node.inner_end >= node.inner_start
    {
        return videos(&src[node.inner_start as usize..=node.inner_end as usize]);
    }
    false
}

fn link_density(s: &Stats) -> f64 {
    if s.text == 0 {
        0.0
    } else {
        s.link as f64 / s.text as f64
    }
}

/// As .NET's double.CompareTo: NaN is the smallest, -0 and 0 are equal.
fn compare_f64(a: f64, b: f64) -> Ordering {
    match a.partial_cmp(&b) {
        Some(o) => o,
        None => a.is_nan().cmp(&b.is_nan()).reverse(),
    }
}

// ----- JSON-LD -----

fn is_article_type(t: &str) -> bool {
    if t.is_empty() {
        return false;
    }
    let t = match t.rfind('/') {
        Some(slash) => &t[slash + 1..], // "http://example.org/vocab/NewsArticle"
        None => t,
    };
    [
        "Article",
        "AdvertiserContentArticle",
        "NewsArticle",
        "AnalysisNewsArticle",
        "AskPublicNewsArticle",
        "BackgroundNewsArticle",
        "OpinionNewsArticle",
        "ReportageNewsArticle",
        "ReviewNewsArticle",
        "Report",
        "SatiricalArticle",
        "ScholarlyArticle",
        "MedicalScholarlyArticle",
        "SocialMediaPosting",
        "BlogPosting",
        "LiveBlogPosting",
        "DiscussionForumPosting",
        "TechArticle",
        "APIReference",
        "Recipe",
        "HowTo",
    ]
    .contains(&t)
}

/// A string property, trimmed; None when missing, not a string or blank.
fn json_string(v: &JsonValue, property: &str) -> Option<String> {
    match v.get(property) {
        Some(JsonValue::String(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
        _ => None,
    }
}

/// "name" of an object, the names of an array of them joined with ", ", or a plain string.
fn names(author: &JsonValue) -> Option<String> {
    match author {
        JsonValue::String(s) => Some(s.clone()),
        JsonValue::Object(_) => json_string(author, "name"),
        JsonValue::Array(items) => {
            let list: Vec<String> = items
                .iter()
                .filter_map(names)
                .filter(|n| !n.is_empty())
                .map(|n| n.trim().to_string())
                .collect();
            (!list.is_empty()).then(|| list.join(", "))
        }
        _ => None,
    }
}

fn image_url(image: &JsonValue) -> Option<String> {
    match image {
        JsonValue::String(s) => Some(s.clone()),
        JsonValue::Object(_) => {
            json_string(image, "url").or_else(|| json_string(image, "contentUrl"))
        }
        JsonValue::Array(items) => items.iter().filter_map(image_url).find(|u| !u.is_empty()),
        _ => None,
    }
}

/// Entities decoded (the values may hold entities written twice, "&amp;amp;") and line breaks and runs of
/// whitespace made one space; None when nothing is left.
fn tidy(value: Option<String>) -> Option<String> {
    let value = value?;
    let decoded = decode(&value, false);
    let t = collapse_spaces(&decoded);
    let t = t.trim();
    (!t.is_empty()).then(|| t.to_string())
}

/// The address when it is an http or https one (made absolute, or relative on a page without an address); None
/// otherwise.
fn web_address(url: String) -> Option<String> {
    if url.is_empty() {
        return None;
    }
    if !is_absolute_link(&url) {
        // relative: it has no scheme of its own, unless a ':' comes before any '/', '?' or '#'
        let colon = url.find(':');
        let stop = url.find(['/', '?', '#']);
        return match (colon, stop) {
            (Some(c), Some(s)) if c < s => None,
            (Some(_), None) => None,
            _ => Some(url),
        };
    }
    let t = url.trim();
    let scheme = &t[..t.find(':').unwrap_or(0)];
    (scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")).then_some(url)
}

fn null_if_empty(value: Option<String>) -> Option<String> {
    let value = value?;
    let t = value.trim();
    if t.is_empty() {
        None
    } else if t.len() == value.len() {
        Some(value)
    } else {
        Some(t.to_string())
    }
}

// ----- chars and words -----

/// The length in UTF-16 code units, as .NET counts a string.
fn len16(s: &str) -> usize {
    if s.is_ascii() {
        s.len()
    } else {
        s.chars().map(char::len_utf16).sum()
    }
}

/// The markup of a tag, `src[start..=end]` (`end` is the last byte of a char: the '>' or the end of the page).
fn markup<'s>(src: &'s str, n: &NodeData) -> &'s str {
    let end = (n.end as usize + 1).min(src.len());
    src.get(n.start as usize..end).unwrap_or("")
}

/// Whether .NET's `End - Start` of this markup, its UTF-16 code units less the last char's one, is at most
/// SHORT_ELEMENT_CHARS: at most 3 bytes make one.
fn short_span(s: &str) -> bool {
    let limit = SHORT_ELEMENT_CHARS + 1;
    if s.len() <= limit {
        return true;
    }
    if s.len() > 3 * limit {
        return false;
    }
    len16(s) <= limit
}

/// .NET's char.ToLowerInvariant: the simple lower case of the char, as Rust has it, except for İ and for chars
/// newer than the tables of .NET.
fn lower_invariant(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_lowercase();
    }
    let mut lower = c.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(l), None) if l != c => {
            if (c as u32) < 0x10000 && LOWER_KEPT.binary_search(&(c as u32 as u16)).is_ok() {
                c
            } else {
                l
            }
        }
        _ => c,
    }
}

fn in_ranges(c: char, ranges: &[(u16, u16)]) -> bool {
    let c = c as u32;
    if c > 0xFFFF {
        return false;
    }
    let c = c as u16;
    ranges
        .binary_search_by(|&(lo, hi)| {
            if hi < c {
                Ordering::Less
            } else if lo > c {
                Ordering::Greater
            } else {
                Ordering::Equal
            }
        })
        .is_ok()
}

/// `\w` of .NET's regular expressions; a char outside the BMP is two surrogates there, which are not.
fn is_word(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphanumeric() || c == '_';
    }
    in_ranges(c, &WORD)
}

/// A word char for `\b`: .NET counts the zero-width joiners in too.
fn is_boundary_word(c: char) -> bool {
    is_word(c) || c == '\u{200D}' || c == '\u{200C}'
}

/// The words of a text as `\W+` splits it, after `ToLowerInvariant`.
fn words(s: &str) -> Vec<String> {
    let mut list = Vec::new();
    let mut word = String::new();
    for c in s.chars() {
        let c = lower_invariant(c);
        if is_word(c) {
            word.push(c);
        } else if !word.is_empty() {
            list.push(std::mem::take(&mut word));
        }
    }
    if !word.is_empty() {
        list.push(word);
    }
    list
}

/// How much of `b` is in `a`, by words: 1 when every word of b is in a.
fn text_similarity(a: &str, b: &str) -> f64 {
    let tokens_a: HashSet<String> = words(a).into_iter().collect();
    let tokens_b = words(b);
    if tokens_a.is_empty() || tokens_b.is_empty() {
        return 0.0;
    }
    let joined = |list: &mut dyn Iterator<Item = &String>| -> usize {
        let mut n = 0;
        let mut length = 0;
        for t in list {
            length += len16(t);
            n += 1;
        }
        if n == 0 {
            0
        } else {
            length + n - 1
        }
    };
    let unique = joined(&mut tokens_b.iter().filter(|t| !tokens_a.contains(*t)));
    let all = joined(&mut tokens_b.iter());
    1.0 - unique as f64 / all as f64
}

fn word_count(s: &str) -> usize {
    s.split_whitespace().count()
}

/// Runs of whitespace made one space (`\s+` replaced with " ").
fn collapse_spaces(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = false;
    for c in s.chars() {
        if c.is_whitespace() {
            if !space {
                out.push(' ');
            }
            space = true;
        } else {
            out.push(c);
            space = false;
        }
    }
    out
}

// ----- Readability's patterns -----
//
// The regular expressions of Readability (as .NET runs them, case-insensitive and culture-invariant), written out:
// the patterns are plain words, and .NET matches an ASCII letter of them only with itself in either case, and 'k'
// also with the Kelvin sign.

#[rustfmt::skip]
const UNLIKELY: &[&str] = &[
    "-ad-", "ai2html", "banner", "breadcrumbs", "combx", "comment", "community", "cover-wrap", "disqus", "extra",
    "footer", "gdpr", "header", "legends", "menu", "related", "remark", "replies", "rss", "shoutbox", "sidebar",
    "skyscraper", "social", "sponsor", "supplemental", "ad-break", "agegate", "pagination", "pager", "popup",
    "yom-remote",
];
#[rustfmt::skip]
const MAYBE_CANDIDATE: &[&str] = &[
    "and", "article", "body", "column", "content", "main", "mathjax", "shadow",
];
#[rustfmt::skip]
const POSITIVE: &[&str] = &[
    "article", "body", "content", "entry", "hentry", "h-entry", "main", "page", "pagination", "post", "text",
    "blog", "story",
];
#[rustfmt::skip]
const NEGATIVE: &[&str] = &[
    "-ad-", "hidden", " hid ", "banner", "combx", "comment", "com-", "contact", "footer", "gdpr", "masthead",
    "media", "meta", "outbrain", "promo", "related", "scroll", "share", "shoutbox", "sidebar", "skyscraper",
    "sponsor", "shopping", "tags", "widget",
];
const BYLINE: &[&str] = &["byline", "author", "dateline", "writtenby", "p-author"];

/// The text for matching words of ASCII letters case-insensitively: ASCII in lower case, the Kelvin sign as 'k'.
fn fold(s: &str) -> std::borrow::Cow<'_, str> {
    if s.bytes().all(|c| !c.is_ascii_uppercase() && c < 0x80) {
        return std::borrow::Cow::Borrowed(s);
    }
    std::borrow::Cow::Owned(
        s.chars()
            .map(|c| {
                if c == '\u{212A}' {
                    'k'
                } else {
                    c.to_ascii_lowercase()
                }
            })
            .collect(),
    )
}

/// The positions of a word in a short text (memmem would build a searcher for every call).
fn find_iter<'a>(text: &'a str, word: &'a str) -> impl Iterator<Item = usize> + 'a {
    let (t, w) = (text.as_bytes(), word.as_bytes());
    let last = (t.len() + 1).saturating_sub(w.len());
    (0..last).filter(move |&i| t[i] == w[0] && &t[i..i + w.len()] == w)
}

// The word lists a class or an id is matched with, as bits.
const L_UNLIKELY: u8 = 1;
const L_MAYBE: u8 = 2;
const L_BYLINE: u8 = 4;
const L_NEGATIVE: u8 = 8;
const L_POSITIVE: u8 = 16;

/// The words of all the lists by their first byte, with the lists each one is in.
static WORDS_BY_FIRST: LazyLock<Vec<Vec<(&'static str, u8)>>> = LazyLock::new(|| {
    let mut table: Vec<Vec<(&'static str, u8)>> = vec![Vec::new(); 256];
    for (list, bit) in [
        (UNLIKELY, L_UNLIKELY),
        (MAYBE_CANDIDATE, L_MAYBE),
        (BYLINE, L_BYLINE),
        (NEGATIVE, L_NEGATIVE),
        (POSITIVE, L_POSITIVE),
    ] {
        for &w in list {
            let row = &mut table[w.as_bytes()[0] as usize];
            match row.iter_mut().find(|(x, _)| *x == w) {
                Some((_, bits)) => *bits |= bit,
                None => row.push((w, bit)),
            }
        }
    }
    table
});

/// The lists that have a word in the folded text, in one pass over it.
fn lists_in(folded: &str) -> u8 {
    let t = folded.as_bytes();
    let mut found = 0;
    for i in 0..t.len() {
        for &(w, bits) in &WORDS_BY_FIRST[t[i] as usize] {
            if found & bits != bits && t[i..].starts_with(w.as_bytes()) {
                found |= bits;
            }
        }
    }
    found
}

/// What Readability's patterns find in a class or an id: the lists with a word in it, M_SHARE, and its weight (-25
/// when NEGATIVE matches it, +25 when POSITIVE does).
fn value_info(v: &str) -> (u8, u8, i32) {
    let f = fold(v);
    let lists = lists_in(&f);
    let mut weight = 0;
    if lists & L_NEGATIVE != 0 || negative_anchored(&f) {
        weight -= 25;
    }
    if lists & L_POSITIVE != 0 {
        weight += 25;
    }
    let share = if share(v) { M_SHARE } else { 0 };
    (lists, share, weight)
}

/// `$` of .NET: the end, or before a '\n' that ends the text.
fn at_end(s: &str, i: usize) -> bool {
    i == s.len() || i + 1 == s.len() && s.as_bytes()[i] == b'\n'
}

/// The anchored words of Readability's NEGATIVE pattern: `^hid$| hid$|^hid ` (" hid " is in the list).
fn negative_anchored(folded: &str) -> bool {
    if folded.starts_with("hid") && (at_end(folded, 3) || folded[3..].starts_with(' ')) {
        return true;
    }
    find_iter(folded, " hid").any(|i| at_end(folded, i + 4))
}

/// `(\b|_)(share|sharedaddy)(\b|_)`.
fn share(s: &str) -> bool {
    let f = fold(s);
    let f = f.as_ref();
    let edge = |c: Option<char>| -> bool { c.map_or(true, |c| c == '_' || !is_boundary_word(c)) };
    let found = find_iter(f, "share").any(|i| {
        edge(f[..i].chars().next_back())
            && (edge(f[i + 5..].chars().next())
                || f[i + 5..].starts_with("daddy") && edge(f[i + 10..].chars().next()))
    });
    found
}

/// `display\s*:\s*none|visibility\s*:\s*hidden`.
fn hidden_style(style: &str) -> bool {
    let f = fold(style);
    let f = f.as_ref();
    let after = |word: &str, value: &str| -> bool {
        find_iter(f, word).any(|i| {
            let rest = f[i + word.len()..].trim_start();
            rest.strip_prefix(':')
                .is_some_and(|r| r.trim_start().starts_with(value))
        })
    };
    after("display", "none") || after("visibility", "hidden")
}

/// `\/\/(www\.)?((dailymotion|youtube|youtube-nocookie|player\.vimeo|v\.qq|bilibili|live.bilibili)\.com|
/// (archive|upload\.wikimedia)\.org|player\.twitch\.tv)`.
fn videos(value: &str) -> bool {
    let f = fold(value);
    let f = f.as_ref();
    let host = |r: &str| -> bool {
        const HOSTS: [&str; 9] = [
            "dailymotion.com",
            "youtube.com",
            "youtube-nocookie.com",
            "player.vimeo.com",
            "v.qq.com",
            "bilibili.com",
            "archive.org",
            "upload.wikimedia.org",
            "player.twitch.tv",
        ];
        if HOSTS.iter().any(|h| r.starts_with(h)) {
            return true;
        }
        // live.bilibili: the '.' is any char but a line break
        let Some(rest) = r.strip_prefix("live") else {
            return false;
        };
        let mut chars = rest.chars();
        matches!(chars.next(), Some(c) if c != '\n') && chars.as_str().starts_with("bilibili.com")
    };
    let found = find_iter(f, "//").any(|i| {
        let r = &f[i + 2..];
        r.strip_prefix("www.").is_some_and(host) || host(r)
    });
    found
}

/// The words of a text in lower case when it is all of one, `^(...)$`.
fn whole_text_lower(text: &str) -> String {
    let t = text.strip_suffix('\n').unwrap_or(text);
    t.chars().map(lower_invariant).collect()
}

/// `^(ad(vertising|vertisement)?|pub(licité)?|werb(ung)?|广告|Реклама|Anuncio)$`.
fn ad_words(text: &str) -> bool {
    let t = whole_text_lower(text);
    [
        "ad",
        "advertising",
        "advertisement",
        "pub",
        "publicité",
        "werb",
        "werbung",
        "广告",
        "реклама",
        "anuncio",
    ]
    .contains(&t.as_str())
}

/// `^((loading|正在加载|Загрузка|chargement|cargando)(…|\.\.\.)?)$`.
fn loading_words(text: &str) -> bool {
    let t = whole_text_lower(text);
    ["loading", "正在加载", "загрузка", "chargement", "cargando"]
        .iter()
        .any(|w| {
            t.strip_prefix(w)
                .is_some_and(|rest| rest.is_empty() || rest == "…" || rest == "...")
        })
}

/// The separators of a title: `[\|\-–—\\\/>»]`.
const SEPARATORS: &[char] = &['|', '-', '–', '—', '\\', '/', '>', '»'];
const HIERARCHICAL: &[char] = &['\\', '/', '>', '»'];

/// ` [separator] ` in the text.
fn has_separator(s: &str, set: &[char]) -> bool {
    let c: Vec<char> = s.chars().collect();
    c.windows(3)
        .any(|w| w[0] == ' ' && set.contains(&w[1]) && w[2] == ' ')
}

/// `(.*)[separator] .*` replaced with `$1`: each line cut before its last separator that a space follows.
fn before_last_separator(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for (n, line) in s.split('\n').enumerate() {
        if n > 0 {
            out.push('\n');
        }
        let mut cut = None;
        let mut prev: Option<(usize, char)> = None;
        for (i, c) in line.char_indices() {
            if let Some((p, pc)) = prev {
                if c == ' ' && SEPARATORS.contains(&pc) {
                    cut = Some(p);
                }
            }
            prev = Some((i, c));
        }
        out.push_str(match cut {
            Some(p) => &line[..p],
            None => line,
        });
    }
    out
}

/// `[^separator]*[separator](.*)` replaced with `$1`: what follows each separator to the end of its line, the text
/// before it (line breaks too) dropped.
fn after_first_separator(s: &str) -> String {
    let mut out = String::new();
    let mut p = 0;
    loop {
        let Some(f) = s[p..].find(SEPARATORS).map(|f| p + f) else {
            out.push_str(&s[p..]);
            break;
        };
        let after = f + s[f..].chars().next().unwrap().len_utf8();
        let e = s[after..].find('\n').map_or(s.len(), |e| after + e);
        out.push_str(&s[after..e]);
        p = e;
        if p == s.len() {
            break;
        }
    }
    out
}

/// `[separator]+` removed.
fn remove_separators(s: &str) -> String {
    s.chars().filter(|c| !SEPARATORS.contains(c)).collect()
}

/// Whether `s[at..]` starts with an ASCII word, case-insensitively; the end of it.
fn word_at(s: &str, at: usize, word: &str) -> Option<usize> {
    let mut i = at;
    for w in word.bytes() {
        let rest = &s.as_bytes()[i..];
        match rest.first() {
            Some(&c) if c.to_ascii_lowercase() == w => i += 1,
            _ if w == b'k' && rest.starts_with("\u{212A}".as_bytes()) => i += 3,
            _ => return None,
        }
    }
    Some(i)
}

fn skip_spaces(s: &str, mut i: usize) -> usize {
    while let Some(c) = s[i..].chars().next() {
        if !c.is_whitespace() {
            break;
        }
        i += c.len_utf8();
    }
    i
}

/// The next match of `\s*(article|dc|dcterm|og|twitter)\s*:\s*(author|creator|description|published_time|title|
/// site_name|image|image:src|image:url|image:secure_url)(?![\w:.-])\s*` from `from`: its start and end. A name that
/// ends there: "og:image" is not the start of "og:image:type" (whose "image/jpeg" took the place of the image's
/// address). The start is free, as in Readability: "og:article:author" gives "article:author".
fn meta_property(s: &str, from: usize) -> Option<(usize, usize)> {
    const PREFIXES: [&str; 5] = ["article", "dc", "dcterm", "og", "twitter"];
    const NAMES: [&str; 10] = [
        "author",
        "creator",
        "description",
        "published_time",
        "title",
        "site_name",
        "image",
        "image:src",
        "image:url",
        "image:secure_url",
    ];
    let mut p = from;
    while p <= s.len() {
        let q = skip_spaces(s, p);
        for prefix in PREFIXES {
            let Some(r) = word_at(s, q, prefix) else {
                continue;
            };
            let r = skip_spaces(s, r);
            if s.as_bytes().get(r) != Some(&b':') {
                continue;
            }
            let r = skip_spaces(s, r + 1);
            for name in NAMES {
                let Some(e) = word_at(s, r, name) else {
                    continue;
                };
                let free = s[e..]
                    .chars()
                    .next()
                    .map_or(true, |c| !(is_word(c) || c == ':' || c == '.' || c == '-'));
                if free {
                    return Some((p, skip_spaces(s, e)));
                }
            }
        }
        match s[p..].chars().next() {
            Some(c) => p += c.len_utf8(),
            None => break,
        }
    }
    None
}

/// `^\s*(?:(dc|dcterm|og|twitter|parsely|weibo:(article|webpage))\s*[-\.:]\s*)?(author|creator|pub-date|description|
/// title|site_name|date|image|image:src)\s*$`.
fn meta_name(name: &str) -> bool {
    const PREFIXES: [&str; 7] = [
        "dc",
        "dcterm",
        "og",
        "twitter",
        "parsely",
        "weibo:article",
        "weibo:webpage",
    ];
    const NAMES: [&str; 9] = [
        "author",
        "creator",
        "pub-date",
        "description",
        "title",
        "site_name",
        "date",
        "image",
        "image:src",
    ];
    let t = name.trim();
    let is_name = |r: &str| NAMES.iter().any(|n| word_at(r, 0, n) == Some(r.len()));
    if is_name(t) {
        return true;
    }
    PREFIXES.iter().any(|prefix| {
        word_at(t, 0, prefix).is_some_and(|r| {
            let r = skip_spaces(t, r);
            matches!(t.as_bytes().get(r), Some(b'-' | b'.' | b':'))
                && is_name(&t[skip_spaces(t, r + 1)..])
        })
    })
}
