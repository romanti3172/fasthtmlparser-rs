# Conformance data for the ports

The ports of z3l.FastHtmlParser (Go, Rust, Java, JavaScript / TypeScript, Python, PHP, Ruby, C, C++) are checked
against what this .NET library makes of the same pages. This folder is the canonical copy of the tool that writes
that data; each port keeps a copy in its own `tools/conformance` and its own `testdata`.

| File | What it does |
|---|---|
| `make_inputs.py` | The parser's input pages (`testdata/conformance/input`): the AngleSharp cross-check snippets of the tests plus extra cases. |
| `make_queries.py` | The XPath and CSS queries (`testdata/conformance/queries.json`). |
| `make_feature_inputs.py` | The input pages of the features (attributes, forms, Markdown, Sanitize, JSON-LD, Article): every HTML string literal of their tests, plus a forms page and a JSON-LD page written here. |
| `Program.cs` | The tag and query dump. |
| `Features.cs` | The feature dump. |

In this repository `dump.csproj` builds against `src/`; a copy in a port builds against the package of the version
named there, or against a checkout with `-p:FastHtmlParserProject=<path to the .csproj>`.

```sh
# the parser: every tag, and the results of the queries
dotnet run -c Release -- <input dir> <expected dir> queries.json

# the features, on the parser's pages and on the feature pages
python make_feature_inputs.py <z3l.FastHtmlParser checkout> <port>/testdata/features/input
dotnet run -c Release -- features <port>/testdata/conformance/input <port>/testdata/features/expected-conformance
dotnet run -c Release -- features <port>/testdata/features/input    <port>/testdata/features/expected

# Article() on the 130 test pages of Mozilla Readability (clone github.com/mozilla/readability; the pages stay
# there, Apache License 2.0, only the results are kept)
dotnet run -c Release -- articles <readability>/test/test-pages <port>/testdata/features/expected-articles
```

## The feature data

One JSON file per page. Tags are named by their index in document order (as in the tag dump), positions are UTF-8
byte offsets. Strings are compared byte for byte unless a field says otherwise.

- `attributes`: `[tag, [[name, value, body, hasValue], ...]]` for every tag with attributes: `Attributes()`.
- `forms`: every form of `Forms()`: `tag`, `action`, `method`, `enctype`, `controls` (tags), `fields` (`Fields()`,
  `[name, value]` pairs in order) and `fieldsBySubmitter` (`[control, fields]`: `Fields(control)` for each control,
  also the ones that cannot submit). `formOf`: `[tag, form tag]` for every tag whose `Form()` is not null.
- `markdown`: `page` (`Markdown()`), `pageNoLinksNoImages`, `pageLinksOnly` (`Images = false`), `text`
  (`HtmlText.ToMarkdown(source)`, no page URL), `scopes` (`[tag, Markdown(), Markdown(no links, no images)]` for up
  to six blocks: `article, main, table, ul, ol, blockquote, pre, dl, form, p`).
- `sanitize`: `page` (`Sanitize()`), `pageA` and `pageB` (the two option sets in `Features.cs`), `text`
  (`HtmlText.Sanitize(source)`), `scopes` (`[tag, Sanitize()]`, same blocks).
- `jsonLd`: `items` (`types`, `id`, `position`, `value`, and `getters`: for each property of the item what
  `GetString`, `GetStrings`, `GetDecimal` (invariant text), `GetUrl`, `GetUrls` and `GetItems` give), `errors`
  (positions only: the messages come from each language's JSON reader), `findAll` (for every `@type` on the page)
  and `findById` (for every `@id`). Compare `value` as JSON, not as text.
- `probablyReadable`, `article`: `IsProbablyReadable()` and `Article()` (null when there is none) with `title`,
  `byline`, `excerpt`, `siteName`, `publishedTime`, `image`, `language`, `content`, `textContent` and `length`
  (UTF-16 code units, as .NET counts).

The page URL is `https://Example.com:443/catalog/page-1.html?sort=asc#top`, as for the tag dump; the Mozilla pages
use `http://fakehost/test/page.html`, as Readability's own tests do.
