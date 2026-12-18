# Changelog

Releases before this file are described in the GitHub releases and tags of the repository.

## Unreleased

Bringing the port up to z3l.FastHtmlParser 1.9 (to be released as 1.10.0 with the .NET version and the other ports).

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
- Conformance with the .NET version for these features (`src/tests_features.rs`) on 613 pages. The conformance tool
  in `tools/conformance` is the new canonical copy from z3l.FastHtmlParser, and `testdata/features` holds the .NET
  data of all features (Markdown, Sanitize, JSON-LD and Article too, for the next stages). Markdown and Sanitize:
  613 pages and 647 blocks each, all fields identical.

### Changed

- Links are resolved as .NET's `System.Uri` resolves them in three more cases (found by the Markdown conformance):
  a relative link whose first segment has a ':' that is no scheme (`java script:x`, `a b:c`) and a link with a control
  char (`jav&#x09;ascript:x`) are resolved as paths instead of being returned as written, and a path with a space or a
  non-ASCII char keeps its other chars as written (`/a b/c(d)` gave `/a b/c%28d%29`). This changes `href()` and
  `src()` for such links only.
- `href="#"` (and any link that is only "#") resolves to the page with an empty fragment (`…/page.html?q=1#`), as
  `System.Uri` resolves it; it gave the page's own fragment (found by the Sanitize conformance).
