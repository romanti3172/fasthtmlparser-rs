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
- Conformance with the .NET version for these features (`src/tests_features.rs`) on 613 pages. The conformance tool
  in `tools/conformance` is the new canonical copy from z3l.FastHtmlParser, and `testdata/features` holds the .NET
  data of all features (Markdown, Sanitize, JSON-LD and Article too, for the next stages).
