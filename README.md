# fasthtmlparser

[![CI](https://github.com/romanti3172/fasthtmlparser-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/romanti3172/fasthtmlparser-rs/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/fasthtmlparser.svg)](https://crates.io/crates/fasthtmlparser)
[![docs.rs](https://docs.rs/fasthtmlparser/badge.svg)](https://docs.rs/fasthtmlparser)

Rust port of [z3l.FastHtmlParser](https://github.com/romanti3172/z3l.FastHtmlParser): a fast HTML / XML parser for
scraping, with **XPath 1.0** and **CSS selectors**. It is built for extracting data, not for building a DOM: a page
becomes a flat list of tags that hold only positions in the source. Text, attributes and entities are read when you
ask for them, and a value that needs no decoding is a slice of the page.

**[fasthtmlparser.com](https://fasthtmlparser.com)** · [Documentation](https://fasthtmlparser.com/docs) · [Benchmarks](#benchmarks) · [License](#license)

## Features

- **CSS selectors and XPath 1.0**: `doc.css(...)`, `doc.xpath(...)`, compiled and cached.
- **Text as a reader sees it**, attributes decoded, links made absolute.
- **Forms** as a browser submits them: `form.fields(None)`.
- **HTML to Markdown** with tables, lists and code blocks: `doc.markdown()`.
- **Article extraction** by the method of Mozilla's Readability: `doc.article()`.
- **HTML sanitizer** for untrusted markup: `doc.sanitize()`.
- **JSON-LD**: the schema.org products, prices and articles of a page: `doc.json_ld()`.
- **The same results** as the .NET original and the ports to [other languages](https://fasthtmlparser.com/#languages), checked on the same test pages.

## Install

```toml
[dependencies]
fasthtmlparser = "1.10"
```

Rust 1.80 or later; one dependency (`memchr`).

## Quick start

```rust
use fasthtmlparser::Document;

let html = r#"<article class="book"><h3><a href="b/1">A Light in the Attic</a></h3><p class="price">£51.77</p></article>"#;
let doc = Document::parse_with_url(html, "https://example.com/");

for book in doc.css("article.book") {
    let link = book.css_first("h3 a").unwrap();
    println!("{} {} {}", link.text(), link.href(), book.css_first("p.price").unwrap().text());
}
println!("{}", doc.markdown());
```

## Documentation

- [Documentation](https://fasthtmlparser.com/docs) and [guides](https://fasthtmlparser.com/guides): HTML to Markdown, article
  extraction, JSON-LD.
- Try it without installing: [the tag tree, CSS and XPath of any page](https://fasthtmlparser.com/#try), [a page as Markdown for RAG](https://fasthtmlparser.com/html-to-markdown-for-rag).
- Below: [the API in one page](#the-api-in-one-page), [attributes and forms](#attributes-and-forms), [markdown](#markdown), [sanitizing HTML](#sanitizing-html), [structured data (JSON-LD)](#structured-data-json-ld), [article extraction (Readability)](#article-extraction-readability),
  [benchmarks](#benchmarks).

## The API in one page

```rust
use fasthtmlparser::{attr, by, by_name, CssQuery, Document, Tag, XPathQuery};

let page = r#"<html><body>
  <article class="product_pod"><h3><a href="b/1" title="A Light in the Attic">A Light...</a></h3>
    <p class="price_color">£51.77</p><p class="star-rating Three"></p></article>
  <dl><dt>Price</dt><dd>£51.77</dd></dl>
</body></html>"#;
let doc = Document::parse_with_url(page, "https://example.com/catalog/"); // or Document::parse(page)

// CSS selectors, as querySelectorAll / querySelector / matches
for pod in doc.css("article.product_pod") {
    let title = pod.css_first("h3 a").map(|a| a.attr("title"));
    let price = pod.css_first("p.price_color").map(|p| p.text());
    assert_eq!(title.as_deref(), Some("A Light in the Attic"));
    assert_eq!(price.as_deref(), Some("£51.77"));
}
let pod = doc.css_first("article").unwrap();
assert_eq!(pod.css("> h3").len(), 1); // the children of pod

// XPath 1.0
assert_eq!(doc.xpath_value("//dt[.='Price']/following-sibling::dd[1]"), "£51.77");
assert_eq!(doc.xpath_values("//a[contains(@href, 'b/')]/@href"), ["b/1"]);
assert_eq!(doc.xpath_value("count(//p)"), "2");

// compile once, reuse on any number of pages and threads
let titles = XPathQuery::compile("//article//h3/a/@title").unwrap();
assert_eq!(titles.values(&doc), ["A Light in the Attic"]);
let prices = CssQuery::compile("p.price_color").unwrap();
assert_eq!(prices.all(&doc).len(), 1);

// search by name, class, id, attribute, text
let pod = doc.find(by(Tag::ARTICLE).class("product_pod")).unwrap();
assert_eq!(pod.find(by(Tag::P).class("price_color")).unwrap().text(), "£51.77");
assert!(doc.find(by_name("my-widget").class("x")).is_none()); // any name works as a string

// one-call shortcuts (find_by_name_*, find_all_by_name_*, is_name_*, parent_by_name, next_sibling_by_name, ...)
let dt = doc.find_by_name_text(Tag::DT, "Price").unwrap();
assert_eq!(dt.next_sibling_by_name(Tag::DD).unwrap().text(), "£51.77");

// reading a tag
let a = doc.css_first("h3 a").unwrap();
assert_eq!(a.text(), "A Light...");        // visible text, entities decoded
assert_eq!(a.attr(attr::TITLE), "A Light in the Attic"); // decoded value; attr_raw(): as written
assert_eq!(a.href(), "https://example.com/catalog/b/1"); // absolute URL; src() for src
assert_eq!(a.source(), r#"a href="b/1" title="A Light in the Attic""#); // the opening tag without '<' and '>'
assert_eq!((a.name(), a.depth()), ("a", 4));
let text = doc.find(by(Tag::BODY)).unwrap().text_line_breaks(); // block elements → lines
assert!(text.starts_with("A Light...\n\n£51.77"));

// navigation
assert_eq!(a.parent().unwrap().name(), "h3");
assert_eq!(a.parent_by_name(Tag::ARTICLE), Some(pod));
assert_eq!(pod.children().len(), 3);
assert_eq!(dt.next_sibling().unwrap().name(), "dd");
```

A [`Node`](https://docs.rs/fasthtmlparser/latest/fasthtmlparser/struct.Node.html) is a small `Copy` handle (the
document and an index). A missing tag is `None`, a missing value is `""`. Decoded values are `Cow<str>`: borrowed
from the page when there is nothing to decode. The string methods (`css`, `xpath`, ...) compile and cache the query
and panic on an invalid one, as a `Regex::new(..).unwrap()` would; `CssQuery::compile` / `XPathQuery::compile`
return an error instead. `XPathQuery::nodes` panics on an expression that gives a number or string (check
`is_node_set()`, or use `values` / `value`).

Queries: `by(Tag::DIV)`, `by_name("custom-tag")` or `any()`, then `.class`, `.id`, `.attr`, `.text`, `.id_starts_with`,
`.text_starts_with`, `.body`, `.body_starts_with`, `.source`. A query borrows its strings: searching allocates
nothing. The shortcuts take a `Tag` or a `&str` name. `Tag::*` and `attr::*` cover about 250 tag and 230 attribute
names (HTML, SVG, MathML, RSS, Atom, sitemap); any other attribute name works as a string.

CSS: type, `*`, `#id`, `.class`, attribute selectors with all operators and the `i` / `s` flags, the four combinators,
selector lists, `:first-child`, `:last-child`, `:only-child`, `:*-of-type`, `:nth-child(An+B [of S])` and its relatives,
`:not()`, `:is()`, `:where()`, `:has()`, `:empty`, `:root`, `:scope`, `:link`, `:checked`, `:disabled`, `:enabled`,
`:required`, `:optional`, `:contains("text")`. XPath: all axes except namespace, predicates, `|`, the operators and all
XPath 1.0 functions, plus `ends-with()`, `lower-case()`, `upper-case()`. HTML rules apply: names are case-insensitive,
the string-value of an element is its visible text, attribute values and text are decoded.

Documents are `Send` and `Sync`; a `Document` owns its source (pass a `String` to `Document::parse` to avoid a copy).

## Attributes and forms

`attributes()` lists every attribute of a tag as a browser reads it: names in lower case, values decoded, of
attributes with the same name only the first (`attrs()` gives the raw pairs). `form()` gives the form of a tag (the
`<form>` itself, or the form a control belongs to), `forms()` all forms of the page or of a tag, and `fields()` what a
browser sends when the form is submitted.

```rust
use fasthtmlparser::{by, form_urlencoded, Document, Tag};

let doc = Document::parse_with_url(
    r#"<form method="post" action="./Default.aspx" id="form1">
         <input type="hidden" name="__VIEWSTATE" value="/wEPDwUK&#43;LTk=">
         <input type="text" name="txtSearch" value="phone" DATA-Id=7 disabled2>
         <input type="submit" name="btnSearch" value="Search">
       </form>"#,
    "https://example.com/app/Default.aspx",
);

let input = doc.find(by(Tag::INPUT).attr("name", "txtSearch")).unwrap();
let names: Vec<_> = input.attributes().iter().map(|a| a.name.to_string()).collect();
assert_eq!(names, ["type", "name", "value", "data-id", "disabled2"]);

let form = input.form().unwrap();
assert_eq!(form.action(), "https://example.com/app/Default.aspx");
assert_eq!(form.method(), "post");
assert_eq!(
    form.fields(None),
    [("__VIEWSTATE".to_string(), "/wEPDwUK+LTk=".to_string()), ("txtSearch".into(), "phone".into())]
);

// an ASP.NET postback: send the clicked button too
let button = doc.find(by(Tag::INPUT).attr("name", "btnSearch"));
let body = form_urlencoded(&form.fields(button));
assert_eq!(body, "__VIEWSTATE=%2FwEPDwUK%2BLTk%3D&txtSearch=phone&btnSearch=Search");
```

As in a browser: controls without a name and disabled ones (also inside `<fieldset disabled>`, except in its first
`<legend>`) are left out; a checkbox or radio button is sent only when checked (with its value or `on`; of radio
buttons with one name only the last checked one); a `select` sends its selected options (without `multiple` the last
selected one, or the first enabled option of a drop-down with none selected; an option without a value sends its
text); a `textarea` sends its text; text fields drop line breaks, url and email fields are trimmed; line breaks are sent
as CR LF; controls outside the form with `form="id"` belong to it; submit and image buttons are sent only as the
submitter (`name.x=0`, `name.y=0` for an image), file inputs never. `method()` is `get` (the default), `post` or
`dialog`; `enctype()` `application/x-www-form-urlencoded` (the default), `multipart/form-data` or `text/plain`.

## Markdown

`markdown()` gives a page, or any part of it, as Markdown (CommonMark with the GitHub tables, strikethrough and task
lists): for a language model, a search index, a note to keep. The output is the same, byte for byte, as `Markdown()`
of the .NET version.

```rust
use fasthtmlparser::{by, html_to_markdown, Document, MarkdownOptions, Tag};

let doc = Document::parse_with_url(
    r#"<article><h2>Specs</h2><p>See <a href="/manual">the <b>manual</b></a>.</p>
       <table class="specs"><tr><th>Name</th><th>Value</th></tr><tr><td>Weight</td><td>1.2 kg</td></tr></table>
       <ul><li>light</li><li>fast</li></ul></article>"#,
    "https://example.com/blog/post",
);

let page = doc.markdown(); // the whole page
assert!(page.starts_with("## Specs\n\nSee [the **manual**](https://example.com/manual)."));

let table = doc.css_first("table.specs").unwrap().markdown(); // one part of it
assert_eq!(table, "| Name | Value |\n| --- | --- |\n| Weight | 1.2 kg |");

// only the text and its structure: less to read for a language model
let text = doc.find(by(Tag::ARTICLE)).unwrap().markdown_with(MarkdownOptions { links: false, images: false });
assert_eq!(text, "## Specs\n\nSee the **manual**.\n\n| Name | Value |\n| --- | --- |\n| Weight | 1.2 kg |\n\n- light\n- fast");

assert_eq!(html_to_markdown("<h2>Title</h2><p>Some <b>bold</b> text</p>"), "## Title\n\nSome **bold** text");
```

- Headings, paragraphs, line breaks, emphasis, strikethrough, quotes, rules, nested lists (numbered from their `start`,
  task lists with checkboxes), definition lists, code spans, code blocks with their language (`class="language-…"`),
  links and images with their titles.
- A table of data becomes a GitHub table: `colspan` and `rowspan` keep the columns in place, and a table without
  a heading row gets an empty one. A table that only lays out a page (a table inside it, a single column,
  `role="presentation"`) is written as the blocks in its cells.
- Only what a browser shows: `head`, `script`, `style`, `noscript`, `template`, comments, `svg` and form controls
  are left out.
- Links and images are absolute when the document has a page URL, the same addresses as `href()` gives. An image
  that a script loads on scroll is taken from `data-src`; a link without an address or with a script is written as
  its text. `html_to_markdown` has no page URL: links stay as written.
- Text gets a backslash only where Markdown would read it as its own: `snake_case`, `2 * 3`, `[1]` and `AT&T` stay as
  they are; `*text*`, or a line that starts with `#`, `-` or `1.`, is escaped.
- The Markdown renders as the page reads. Emphasis that Markdown would not take for emphasis (`**Note:**text`,
  `文**「字」**文`) gets an empty comment next to it, two lists in a row get different markers, a link around
  several blocks becomes a link in each of them.
- One pass over the parsed tags, no object per tag, linear time on any markup (`src/tests_markdown.rs` converts
  26 kinds of hostile markup of up to a few MB, such as 100,000 nested quotes or a `colspan=1000` cell over 100,000
  rows). Lines end with LF; the result has no line break at its start or end.

## Sanitizing HTML

`sanitize()` makes untrusted HTML (comments, posts, e-mails, scraped pages) safe to put in a page. The output is the
same, byte for byte, as `Sanitize()` of the .NET version.

```rust
use fasthtmlparser::{sanitize_html, Document, SanitizeOptions};

let safe = sanitize_html(r#"<p onclick="steal()">Hi <script>alert(1)</script></p>"#);
assert_eq!(safe, "<p>Hi </p>");

let mut options = SanitizeOptions {
    link_rel: Some("nofollow noopener".into()), // every link gets this rel
    ..SanitizeOptions::default()
};
options.allowed_attributes.remove("style");
options.allowed_tags.insert("iframe".into()); // video embeds
options.removed_with_content.remove("iframe");

let doc = Document::parse_with_url(
    r#"<a href="../about" style="color:red">About</a> <a href="JaVaScRiPt:alert(1)">x</a>"#,
    "https://example.com/post/1",
);
// relative links made absolute
assert_eq!(
    doc.sanitize_with(&options),
    r#"<a href="https://example.com/about" rel="nofollow noopener">About</a> <a>x</a>"#
);
// one part of the page
assert_eq!(doc.css_first("a").unwrap().sanitize(), r#"<a href="https://example.com/about" style="color: red">About</a>"#);
```

- Only the allowed tags, attributes, URL schemes (`http`, `https`, `mailto`, `tel`, relative) and CSS properties
  with plain values are kept; every set of `SanitizeOptions` can be changed. A tag that is not allowed is left out
  and its text stays; `script`, `style`, form controls, frames and media go with their content.
- Never kept, whatever the options say: event handlers, `srcdoc`, `script`, `style`, `template`, `noscript`, `svg`,
  `math` and the other tags whose content a browser does not read as HTML. Hidden schemes (`JaVaScRiPt:`,
  `jav&#x09;ascript:`, entities, control chars) are found; CSS with `url(`, `expression` or escapes is dropped.
- The result is written anew: lower-case tags, attributes in double quotes, every text and value escaped, every
  element closed and the end tags a browser would imply written where it would imply them. Sanitizing the result
  again changes nothing (`src/tests_sanitize.rs` checks it on random broken markup and on 12 kinds of hostile
  markup, such as 100,000 nested `<div>`, all in linear time).
- `Document::sanitize()` (with a page URL relative links and images are made absolute), `Node::sanitize()` (the tag
  with its content), `sanitize_html()` (no page URL) and their `_with` forms taking `&SanitizeOptions`.

## Structured data (JSON-LD)

`json_ld()` reads the `<script type="application/ld+json">` blocks of a page: the products, offers, breadcrumbs,
articles and organizations it describes for search engines. The items, the getters and the errors are those of
`JsonLd()` of the .NET version.

```rust
use fasthtmlparser::Document;

let doc = Document::parse_with_url(
    r#"<script type="application/ld+json">
    {"@context":"https://schema.org","@graph":[
      {"@type":"BreadcrumbList","itemListElement":[{"@type":"ListItem","position":1,"name":"Phones","item":"/c/phones"}]},
      {"@type":"Product","name":"Phone X","image":{"@type":"ImageObject","url":"/i/x.jpg"},
       "offers":{"@type":"Offer","price":"1 990,50","priceCurrency":"EUR"}}]}
    </script>"#,
    "https://shop.example.com/p/1",
);
let data = doc.json_ld();

let product = data.find("Product").unwrap(); // at the top, in "@graph" or inside another item
let offer = product.get_item("offers").unwrap();
assert_eq!(product.get_string("name").as_deref(), Some("Phone X"));
assert_eq!(offer.get_decimal("price").unwrap().to_string(), "1990.50");
assert_eq!(offer.get_string("priceCurrency").as_deref(), Some("EUR"));
// absolute with the page URL, from a string or an ImageObject
assert_eq!(product.get_url("image").as_deref(), Some("https://shop.example.com/i/x.jpg"));

let crumbs = data.find("BreadcrumbList").unwrap().get_items("itemListElement");
assert_eq!(crumbs[0].get_url("item").as_deref(), Some("https://shop.example.com/c/phones"));
assert!(data.errors().is_empty());
```

- `items()` are the items at the top of the blocks (arrays and `"@graph"` opened); `find` / `find_all` find a type
  at any depth (without the schema.org prefix, in any case), `find_by_id` and `get_items` follow `{"@id"}`
  references.
- The getters take the different ways sites write one thing: `1990` and `"1990"` (and `"1 990,50"`) give the same
  `get_decimal`, a value or an array of them, `&amp;` in strings decoded. `get_decimal` gives a `Decimal` as .NET's
  `decimal` (96 bits, the zeros after the point kept: `"1.50"` prints as `1.50`); `value()` is the item as a
  `JsonValue`, with numbers as written and the properties in their order.
- A block that is not JSON is read again with the usual mistakes put right (raw line breaks and bad escapes in
  strings, trailing commas, comments, CDATA, `<!-- -->`, several objects in one block, a block escaped as HTML); what
  still fails is in `errors()`, with the position of its `<script`. Nothing panics on hostile blocks (100,000 `[`,
  a 1 MB string, deep nesting: tested in `src/tests_jsonld.rs`).
- The JSON reader is the crate's own (no dependency): it takes and refuses what System.Text.Json does with the
  options of the .NET version (comments, trailing commas, a depth of 64, several values in a row).
- The items have the form of JSON-LD whatever the source: microdata and Open Graph will come as calls of their own.
- Known differences, all on text no page writes: an escaped lone surrogate (`"\ud800"`) is read as U+FFFD (a Rust
  string cannot hold it; .NET throws when the string is read), and the Windows paths `\\host\share` and
  `file:///\x` are not resolved as `System.Uri` resolves them.

| JSON-LD of a page: HTML → JSON of its blocks | fasthtmlparser | tl + serde_json | scraper + serde_json |
|---|---:|---:|---:|
| books, 51 KB, + a product block | **99 μs**, 70 KB | 202 μs (2x), 344 KB (5x) | 2,326 μs (24x), 468 KB (7x) |
| books, 55 KB, + a shop graph (2 blocks, 4 KB) | **142 μs**, 85 KB | 245 μs (1.7x), 362 KB (4x) | 2,263 μs (16x), 497 KB (6x) |

`cd bench && cargo run --release -- --jsonld` (Rust 1.100, Ryzen 7 3800X, Windows; time and memory allocated per
page). The others find the blocks with their parser and read them with serde_json; `json_ld()` also repairs, opens
`"@graph"` and makes the items. Parsing the page alone takes 91 μs of the 99 μs.

## Article extraction (Readability)

`article()` finds the main content of a page by the method of Mozilla's Readability (the reader view of Firefox):
the article without the menus, sidebars, comments, ads and footers around it. Its results are those of `Article()`
of the .NET version.

```rust
use fasthtmlparser::Document;

let text = "The quick brown fox jumps over the lazy dog, again and again, while the reporters watch.";
let html = format!(
    r#"<html lang="en"><head><title>Foxes and dogs: a story of a long morning | News</title>
       <meta property="article:published_time" content="2026-11-20"></head><body>
       <nav><a href="/">Home</a> <a href="/news">News</a></nav>
       <article><p>{text}</p><p>{text} <a href="/more">More</a>.</p><p>{text}</p></article>
       <footer>Copyright 2026</footer></body></html>"#
);
let doc = Document::parse_with_url(html, "https://example.com/news/1");

if doc.is_probably_readable_with(50, 5.0) {
    // the quick test passes over lists and search pages
    let article = doc.article().unwrap();
    assert_eq!(article.title.as_deref(), Some("Foxes and dogs: a story of a long morning"));
    assert_eq!(article.published_time.as_deref(), Some("2026-11-20"));
    assert!(article.content.contains(r#"<a href="https://example.com/more">More</a>"#)); // clean HTML
    assert!(!article.text_content().contains("Copyright"));
    let markdown = article.markdown(); // for a language model
    assert!(markdown.contains("[More](https://example.com/more)"));
}
```

- `title`, `byline`, `excerpt`, `site_name`, `published_time`, `image` come from JSON-LD, Open Graph, Twitter and
  Dublin Core metadata, or from the page itself (`<title>` without the site name, a byline, the first paragraph);
  `language` from `<html lang>`. JSON-LD is read by the reader of `json_ld()`; `{"@id"}` references are not
  followed (on real pages the publisher they lead to is the company, not the site).
- `content` is the article as clean HTML, written by the sanitizer: paragraphs, headings, lists, tables of data,
  links, images (lazy ones from `data-src`) and code, absolute with the page URL; `markdown()` and `text_content()`
  are made from it. `length()` counts UTF-16 code units, as Readability (JavaScript) and .NET do.
- The page is not changed: what Readability removes is marked in the tag list and the text is counted in one pass;
  linear time on hostile markup (11 kinds tested). `is_probably_readable()` is Readability's `isProbablyReaderable`.
- `html_to_article(html, page_url)` and `is_probably_readable(html)` take a string of HTML.

| Article of a page: HTML → metadata, clean HTML, text | fasthtmlparser | dom_smoothie | readability |
|---|---:|---:|---:|
| ars-1, 54 KB | **518 μs**, 217 KB | 2,177 μs (4x), 566 KB | 2,965 μs (6x), 529 KB |
| medium-1, 116 KB | **1,277 μs**, 415 KB | 4,821 μs (4x), 863 KB | 6,035 μs (5x), 887 KB |
| wikipedia, 238 KB | **5,420 μs**, 1,792 KB | 14,052 μs (2.6x), 3,114 KB | 33,514 μs (6x), 3,683 KB |
| nytimes-1, 301 KB | **2,197 μs**, 949 KB | 10,465 μs (4.8x), 2,594 KB | 15,066 μs (6.9x), 2,618 KB |
| all 130 test pages, 25 MB | **162 ms**, 72 MB | 669 ms (4.1x), 170 MB | 1,169 ms (7.2x), 169 MB |

`cd bench && cargo run --release -- --readability` with `FHP_READABILITY_PAGES` set (Rust 1.100, Ryzen 7 3800X,
Windows; time and memory allocated per call, parsing included). [dom_smoothie](https://crates.io/crates/dom_smoothie)
0.20 is a port of Readability.js on dom_query (html5ever); [readability](https://crates.io/crates/readability) 0.3
is a port of arc90's readability on html5ever. `is_probably_readable()` goes over all 130 pages in 38 ms.

## Same results as the .NET version

The conformance tests (`src/tests.rs`) compare the Rust port with z3l.FastHtmlParser 1.4.1 (.NET) on the 121 pages of
the Go port: the test fixtures, broken-markup snippets, edge cases (entities, raw text, comments, XML, custom elements,
600-deep nesting, Unicode whitespace, links of every kind, line breaks), every fixture with `</li> </p> </td> </tr>`
left out, copies with random end tags dropped, names upper-cased and the page cut off, and copies saved with CR LF and
with a lone CR.

- `tags_as_dotnet`: every tag (over 15,000): names, parents, depths, positions (UTF-8 byte offsets), visible text,
  text with line breaks, 10 attribute values, the opening tag source, next / previous tag and sibling, children, the
  resolved href and src, mailto: and tel: values, and the text after the tag must be identical.
- `compile_as_dotnet` and `queries_as_dotnet`: 569 queries. Whether each one compiles must be the same (119 are
  invalid); the 228 XPath and 222 CSS queries that compile are run on every page, on the document and from three tags
  of the page, and every CSS selector is also matched against every tag. Selected tags and values must be identical.
- `no_panics_on_mangled_pages`: the pages cut, spliced and sprinkled with markup and multi-byte text; every method on
  every tag and a set of queries must run without a panic (`FASTHTML_FUZZ_ROUNDS=200` for a longer run).

- `attributes_and_forms_as_dotnet` (`src/tests_features.rs`): `attributes()`, `forms()` (action, method, enctype,
  controls, the fields without a submitter and with each control as the submitter) and `form()` of every tag on 613
  pages: the 121 above and 492 made from the .NET feature tests (`testdata/features`, data from z3l.FastHtmlParser
  1.9). Over 13,000 tags with attributes, 204 forms and 873 tags with a form must be identical.
- `markdown_as_dotnet` (`src/tests_features.rs`): on the same 613 pages, `markdown()` of the page with the default
  options, without links and images and without images, `html_to_markdown()` of the source, and both `markdown()`
  of up to six blocks of each page (647 in all) must be identical, byte for byte. The Markdown of the 14 test pages
  is also compared with the `.md` files the .NET tests save next to them (`testdata/*/*.md`).
- `sanitize_as_dotnet` (`src/tests_features.rs`): on the same 613 pages, `sanitize()` of the page with the default
  options and with the two option sets of the .NET tool (every switch of `SanitizeOptions` used), `sanitize_html()`
  of the source, and `sanitize()` of up to six blocks of each page (647 in all) must be identical, byte for byte.

- `json_ld_as_dotnet` (`src/tests_jsonld.rs`): `json_ld()` on the same 613 pages: the items (types, id, position,
  the value compared as JSON with numbers as written, and `get_string`, `get_strings`, `get_decimal`, `get_url`,
  `get_urls`, `get_items` of every property), the positions of the blocks that could not be read, `find_all` of every
  type and `find_by_id` of every id on the page must be identical. The JSON reader and the decimals are also checked
  against System.Text.Json and .NET's `decimal` case by case.
- `article_and_probably_readable_as_dotnet` and `mozilla_test_pages_as_dotnet` (`src/tests_readability.rs`):
  `is_probably_readable()` and every field of `article()` (title, byline, excerpt, site name, time, image, language,
  content, text, length) on the same 613 pages and on the 130 test pages of Mozilla Readability must be identical
  (the Mozilla pages are not in this repository: set `FHP_READABILITY_PAGES` to `test/test-pages` of a clone of
  github.com/mozilla/readability; CI fetches them).

All pass, with one documented exception: on the page nested 600 levels deep, where the .NET result depends on the
order of an unstable sort.

Intended differences, as in the Go port: `text_line_breaks` joins lines with `"\n"` on every OS, and a missing value
is `""` (or `None` for a tag) where the .NET version returns null. Links resolved against the page are written as
.NET's `System.Uri` writes them (host in lower case, no default port, readable escapes); absolute links are returned
as written. A page given as bytes is read as UTF-8 (`Document::parse_bytes`, invalid sequences become U+FFFD).

## Benchmarks

`cd bench && cargo run --release` (Rust 1.100, AMD Ryzen 7 3800X, Windows; full table in
[`bench-results.md`](bench-results.md)). [scraper](https://crates.io/crates/scraper) parses with html5ever and
selects with `selectors`; [tl](https://crates.io/crates/tl) is a fast zero-copy parser (no entity decoding, no
descendant combinator); [skyscraper](https://crates.io/crates/skyscraper) runs XPath on its own parser. Every library
must extract the same records before anything is timed.

Parse a page:

| Page | fasthtmlparser | tl | scraper | skyscraper |
|---|---:|---:|---:|---:|
| quotes, 11 KB | 17 μs | 35 μs | 369 μs | 427 μs |
| laptops, 38 KB | 52 μs | 151 μs | 1,224 μs | 1,145 μs |
| books, 51 KB | 54 μs | 106 μs | 1,474 μs | 1,361 μs |
| books x10, 510 KB | 568 μs | 2,208 μs | 16,056 μs | 16,536 μs |
| books without `</li>` `</p>` | 59 μs | 107 μs | 1,524 μs | 1,254 μs |

Scrape a page: parse and extract the records. Books: 20 × title, price, rating; quotes: 10 × text, author, tags.

| Task | fasthtmlparser | Other |
|---|---:|---:|
| books, `find` | 85 μs | |
| books, CSS | 89 μs | scraper 1,663 μs, tl 191 μs |
| books, XPath | 190 μs | skyscraper 2,119 μs |
| quotes, `find` | 26 μs | |
| quotes, CSS | 29 μs | scraper 399 μs |

HTML to Markdown: parse the page and convert it, against [htmd](https://crates.io/crates/htmd) 0.8 and
[html2md](https://crates.io/crates/html2md) 0.2 (both on html5ever). Allocated: all the memory a conversion asks
for, the parsed document and the result included (`cargo run --release -- --markdown`).

| Page | fasthtmlparser | htmd | html2md |
|---|---:|---:|---:|
| quotes, 11 KB | **60 μs**, 22 KB | 470 μs (8x), 162 KB | 696 μs (12x), 182 KB |
| laptops, 38 KB | **131 μs**, 71 KB | 1,379 μs (11x), 497 KB | 1,849 μs (14x), 504 KB |
| books, 51 KB | **191 μs**, 97 KB | 1,765 μs (9x), 639 KB | 2,639 μs (14x), 651 KB |
| books x10, 510 KB | **1,862 μs**, 961 KB | 19,451 μs (10x), 5,669 KB | 27,671 μs (15x), 6,354 KB |

Sanitize with the default options: parse the page and sanitize it, against [ammonia](https://crates.io/crates/ammonia)
4 with its default builder (on html5ever); the comment is the one of the .NET benchmark, with the usual tricks in it
(`cargo run --release -- --sanitize`).

| Page | fasthtmlparser | ammonia |
|---|---:|---:|
| a comment, 1 KB | **7.4 μs**, 4 KB | 50 μs (7x), 13 KB |
| quotes, 11 KB | **78 μs**, 30 KB | 520 μs (7x), 143 KB |
| laptops, 38 KB | **177 μs**, 94 KB | 1,564 μs (9x), 373 KB |
| books, 51 KB | **218 μs**, 130 KB | 2,130 μs (10x), 548 KB |
| books x10, 510 KB | **2,054 μs**, 1,282 KB | 20,979 μs (10x), 5,251 KB |

## Layout

- `src/parse.rs`: the scanner and the HTML5 optional-end-tag rules (port of `ParsingCore.cs`)
- `src/attributes.rs`, `src/decode.rs`, `src/text.rs`, `src/textlines.rs`: attributes, character references, visible
  text, text with line breaks
- `src/document.rs`: `Document`, `Node`, `Query`, search and navigation; `src/links.rs`: href / src, mailto:, tel:
- `src/forms.rs`: forms and the fields they submit (port of `HtmlForm.cs`)
- `src/markdown.rs`: HTML to Markdown (port of `Core/Markdown/MarkdownConverter*.cs`); `src/markdown_chars.rs`: the
  Unicode categories it asks about as .NET sees them, generated by `python tools/gen_markdown_chars.py`
- `src/sanitize.rs`: the HTML sanitizer (port of `Core/Sanitizer/*.cs` and `SanitizeOptions.cs`)
- `src/readability.rs`: the article extractor (port of `Core/Readability/ArticleExtractor*.cs`);
  `src/readability_chars.rs`: `\w` of .NET's regular expressions and the chars its `ToLowerInvariant` keeps
- `src/css.rs`: CSS selectors; `src/xpath.rs`: XPath 1.0
- `src/shortcuts.rs`: the one-call shortcuts
- `src/names.rs`, `src/attr_names.rs`, `src/entities.rs`: generated by `python tools/gen.py ../fasthtmlparser` from
  the tables of the Go port (themselves generated from the C# sources)
- `bench/`: benchmarks in their own workspace, so the library has one dependency
- `tools/conformance/`: builds the conformance data from the .NET version (a copy of the canonical tool in
  z3l.FastHtmlParser; `testdata/features` holds the .NET data of every feature)

## Other languages

The same parser is available for:

| Language | Package | Source |
|---|---|---|
| C# (.NET 9 and 10) | [z3l.FastHtmlParser](https://www.nuget.org/packages/z3l.FastHtmlParser) on NuGet | [romanti3172/z3l.FastHtmlParser](https://github.com/romanti3172/z3l.FastHtmlParser) |
| Go | `github.com/romanti3172/fasthtmlparser` | [romanti3172/fasthtmlparser](https://github.com/romanti3172/fasthtmlparser) |
| Rust | [fasthtmlparser](https://crates.io/crates/fasthtmlparser) on crates.io | [romanti3172/fasthtmlparser-rs](https://github.com/romanti3172/fasthtmlparser-rs) |
| JavaScript / TypeScript | [z3l-fasthtmlparser](https://www.npmjs.com/package/z3l-fasthtmlparser) on npm | [romanti3172/fasthtmlparser-js](https://github.com/romanti3172/fasthtmlparser-js) |
| Python | [fasthtmlparser](https://pypi.org/project/fasthtmlparser/) on PyPI | [romanti3172/fasthtmlparser-py](https://github.com/romanti3172/fasthtmlparser-py) |

## License

**Source-available.** Free for individuals and for companies with fewer than 100 people and under about USD 1 million
annual revenue, commercial use included. Larger organizations pay once: USD 1,000 for every z3l library, all versions
([commercial license](https://github.com/romanti3172/z3l.FastHtmlParser/blob/main/COMMERCIAL-LICENSE.md),
[pricing](https://fasthtmlparser.com/#pricing)).

The free part is the [PolyForm Small Business License 1.0.0](https://polyformproject.org/licenses/small-business/1.0.0)
(SPDX `PolyForm-Small-Business-1.0.0`) with additional permissions: see [LICENSE.md](LICENSE.md). It is not an
OSI open-source license.
