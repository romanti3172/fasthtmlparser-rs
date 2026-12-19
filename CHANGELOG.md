# Changelog

Releases before this file are described in the GitHub releases and tags of the repository.

## 1.10.0 (2026-12-19)

The port catches up with z3l.FastHtmlParser and takes its version number: from 1.10.0 the .NET library and every
port are released together, with the same features and the same results on the same conformance data.

### Added

- `Node::attributes()`: every attribute of a tag in source order, as a browser reads them: names in lower case, values
  decoded, of duplicate names only the first. Each `Attribute` has `name`, `value`, `body()` (as written) and
  `has_value()`. `attrs()` (raw names and values) stays as it was.
- Forms: `Node::form()`, `Document::forms()`, `Node::forms()`; `Form` has `action()`, `method()`, `enctype()`,
  `controls()` and `fields(submitter)`: the name / value pairs a browser submits, by the HTML form-submission rules
  (disabled controls and fieldsets, checkboxes and radio buttons, selects, textareas, `form="id"`, the submitter,
  image buttons, CR LF line breaks). `form_urlencoded()` writes pairs as an `application/x-www-form-urlencoded` body
  in their order.
- HTML to Markdown: `Document::markdown()`, `Node::markdown()` (the tag with its content), `html_to_markdown()` (no
  page URL) and their `_with` forms taking `MarkdownOptions { links, images }`. CommonMark with the GitHub tables,
  strikethrough and task lists: headings, lists (nested, numbered from `start`, tasks), definition lists, quotes, code
  spans and fenced code blocks with their language, tables with `colspan` / `rowspan` (layout tables as blocks),
  absolute links and images (lazy `data-src`), escaping only where Markdown would read a char as its own. One pass
  over the tags, linear time on any markup; the output is byte for byte that of the .NET version.
- HTML sanitizer: `Document::sanitize()`, `Node::sanitize()` (the tag with its content), `sanitize_html()` (no page
  URL) and their `_with` forms taking `&SanitizeOptions` (allowed tags, attributes, URL attributes, schemes, CSS
  properties, tags removed with their content, `data-*` attributes, inline images, absolute URLs, a `rel` for every
  link). An allowlist: the result is written anew (lower-case tags, quoted and escaped values, every element closed,
  the end tags a browser would imply), event handlers, `srcdoc`, script, style, template, svg, math and the like are
  never kept whatever the options say, hidden schemes (`jav&#x09;ascript:`, entities, control chars) are found, CSS
  is kept only with plain values. Idempotent, linear time on any markup (12 kinds of hostile markup tested); the
  output is byte for byte that of the .NET version.
- Structured data (schema.org JSON-LD): `Document::json_ld()` reads the `<script type="application/ld+json">` blocks
  into `StructuredData`: `items()` (arrays and `"@graph"` opened, context-only objects left out), `find()`,
  `find_all()` (by type at any depth, without the schema.org prefix, in any case), `find_by_id()` and `errors()`
  (`StructuredDataError` with the position of the block). A `StructuredItem` has `types()`, `id()`, `position()`,
  `source()`, `value()`, `is()`, `has()` and the getters `get_string(s)`, `get_decimal`, `get_url(s)` (made absolute
  against the page), `get_item(s)` (following `{"@id"}` references). Blocks are read again with the usual mistakes
  put right (raw line breaks and bad escapes in strings, trailing commas and semicolons, comments, CDATA,
  `<!-- -->`, several objects in one block, a block escaped as HTML). The model is the .NET one: items in JSON-LD
  form, `StructuredDataSource` for microdata and Open Graph later.
- `JsonValue`: the crate's own JSON value and reader (no new dependency), taking and refusing what System.Text.Json
  does with the options of the .NET version, keeping numbers as written, the order of the properties and repeated
  ones. `Decimal`: .NET's `decimal` (96 bits, scale 0–28, the rounding and the trailing zeros of `decimal.TryParse`
  and `JsonElement.TryGetDecimal`), printed as .NET prints it.
- Article extraction by the method of Mozilla's Readability: `Document::article()` gives an `Article` (`title`,
  `byline`, `excerpt`, `site_name`, `published_time`, `image`, `language`, `content` as sanitized HTML,
  `text_content()`, `markdown()`, `length()` in UTF-16 code units) or None; `is_probably_readable()` and
  `is_probably_readable_with(min_content_length, min_score)` (Readability's `isProbablyReaderable`);
  `html_to_article(html, page_url)` and `is_probably_readable(html)` for a string. The page is not changed: what
  Readability removes is marked in the tag list, the text is counted in one pass, linear time on hostile markup.
  Metadata from JSON-LD (the crate's reader, `{"@id"}` references not followed), Open Graph, Twitter, Dublin Core
  and the page. Identical to .NET on the 613 feature pages and on the 130 test pages of Mozilla Readability, which
  CI fetches at a pinned commit (`FHP_READABILITY_PAGES`); `length` is compared as it is, now that the .NET data
  counts it the same on every OS (the text with "\n" line breaks).
- Conformance with the .NET version for these features (`src/tests_features.rs`) on 613 pages. The conformance tool
  in `tools/conformance` is the new canonical copy from z3l.FastHtmlParser, and `testdata/features` holds the .NET
  data of all features (Markdown, Sanitize, JSON-LD and Article too, for the next stages). Markdown and Sanitize:
  613 pages and 647 blocks each, all fields identical. JSON-LD (`src/tests_jsonld.rs`): 613 pages, every field of
  the items, getters, errors, `find_all` and `find_by_id` identical; also 6,000 random JSON-LD pages and 30,000
  random JSON texts checked against the .NET tool and System.Text.Json during development.

### Changed

- Links are resolved as .NET's `System.Uri` resolves them in three more cases (found by the Markdown conformance):
  a relative link whose first segment has a ':' that is no scheme (`java script:x`, `a b:c`) and a link with a control
  char (`jav&#x09;ascript:x`) are resolved as paths instead of being returned as written, and a path with a space or a
  non-ASCII char keeps its other chars as written (`/a b/c(d)` gave `/a b/c%28d%29`). This changes `href()` and
  `src()` for such links only.
- Links are resolved as `System.Uri` does in more cases (found by the JSON-LD conformance and random pages checked
  against .NET): a '%' that starts no escape is written `%25`, a backslash in the path of an http(s) link is a
  slash, `https:/a` and `https:a` on an https page are relative, `:a` is a path, `C:\x` gives `file:///C:/x`, an
  IPv6 host keeps its brackets, a host with chars System.Uri does not take is not resolved, `<>"{}|^` and the like
  in a path or fragment are kept as written, and U+FFFD, noncharacters and private-use chars (outside the query) are
  written escaped. This changes `href()`, `src()`, Markdown and Sanitize for such links only.
- `href="#"` (and any link that is only "#") resolves to the page with an empty fragment (`…/page.html?q=1#`), as
  `System.Uri` resolves it; it gave the page's own fragment (found by the Sanitize conformance).
