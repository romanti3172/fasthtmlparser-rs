//! Structured data (schema.org): the JSON-LD blocks of a page (`<script type="application/ld+json">`) read into
//! items. A block is read as it is first; when that fails, the mistakes sites make are put right and it is read
//! again.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt;
use std::sync::OnceLock;

use crate::decimal::Decimal;
use crate::decode::decode_html;
use crate::json::{read_values, JsonValue};
use crate::links::{is_absolute_link, resolve, Url};
use crate::{Document, Tag};

/// An array is opened this deep at most when the items of a block are listed.
const MAX_ARRAY_DEPTH: usize = 8;
/// Items inside items are looked for this deep at most.
const MAX_DEPTH: usize = 64;

const SCHEMA_PREFIXES: [&str; 5] = [
    "https://schema.org/",
    "http://schema.org/",
    "https://www.schema.org/",
    "http://www.schema.org/",
    "schema:",
];

/// Where on the page a [`StructuredItem`] was written.
///
/// Every source gives its items in one form, that of JSON-LD (see [`StructuredItem::value`]), so code that reads
/// them does not depend on the source. This version reads JSON-LD; microdata and Open Graph come later with calls of
/// their own, and [`Document::json_ld`] keeps giving JSON-LD only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum StructuredDataSource {
    /// A `<script type="application/ld+json">` block.
    JsonLd,
    /// Microdata: `itemscope`, `itemtype` and `itemprop` attributes. Not read yet.
    Microdata,
    /// Open Graph and the like: `<meta property="og:...">` tags. Not read yet.
    OpenGraph,
}

impl fmt::Display for StructuredDataSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

/// A block of structured data that could not be read, even after the usual mistakes of sites were put right.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructuredDataError {
    /// The kind of the block.
    pub source: StructuredDataSource,
    /// Where the block starts in the page: the byte offset of `<script`.
    pub position: usize,
    /// What is wrong, as the JSON reader said it.
    pub message: String,
}

/// "JsonLd at 120: ..."
impl fmt::Display for StructuredDataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at {}: {}", self.source, self.position, self.message)
    }
}

impl std::error::Error for StructuredDataError {}

struct TopItem {
    value: JsonValue,
    position: usize,
}

/// The structured data of a page (schema.org and the like): the items it describes, such as a product with its
/// offers, a breadcrumb list, an article or an organization, as [`Document::json_ld`] read them.
///
/// [`items`](Self::items) are the items at the top of the blocks: an array and a `"@graph"` are opened, so a page
/// with `{"@graph":[{"@type":"WebPage"},{"@type":"Product"}]}` gives two items. The items inside them (the offers
/// of a product, its brand) are read with [`StructuredItem::get_items`] or found anywhere with
/// [`find_all`](Self::find_all).
///
/// A block that is not JSON even after the usual mistakes are put right (raw line breaks and `\'` in strings,
/// trailing commas and semicolons, comments, CDATA, several objects one after another) is left out and named in
/// [`errors`](Self::errors); nothing panics.
///
/// ```
/// use fasthtmlparser::Document;
///
/// let doc = Document::parse_with_url(
///     r#"<script type="application/ld+json">
///        {"@context":"https://schema.org","@type":"Product","name":"Phone","image":"/i/1.jpg",
///         "offers":{"@type":"Offer","price":"1 990,50","priceCurrency":"EUR"}}
///        </script>"#,
///     "https://shop.example.com/p/1",
/// );
/// let data = doc.json_ld();
/// let product = data.find("Product").unwrap();
/// assert_eq!(product.get_string("name").as_deref(), Some("Phone"));
/// assert_eq!(product.get_url("image").as_deref(), Some("https://shop.example.com/i/1.jpg"));
/// let offer = product.get_item("offers").unwrap();
/// assert_eq!(offer.get_decimal("price").unwrap().to_string(), "1990.50");
/// ```
pub struct StructuredData {
    items: Vec<TopItem>,
    errors: Vec<StructuredDataError>,
    base: Option<Url>,
    ids: OnceLock<HashMap<String, (usize, Vec<u32>)>>,
}

impl fmt::Debug for StructuredData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StructuredData")
            .field("items", &self.items())
            .field("errors", &self.errors)
            .finish()
    }
}

impl Default for StructuredData {
    fn default() -> Self {
        StructuredData::empty()
    }
}

impl StructuredData {
    /// No items and no errors.
    pub fn empty() -> StructuredData {
        StructuredData {
            items: Vec::new(),
            errors: Vec::new(),
            base: None,
            ids: OnceLock::new(),
        }
    }

    /// The items at the top of the blocks, in the order of the page.
    pub fn items(&self) -> Vec<StructuredItem<'_>> {
        (0..self.items.len()).map(|i| self.top(i)).collect()
    }

    /// The number of items at the top of the blocks.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether there are no items (there may still be errors).
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The blocks that could not be read.
    pub fn errors(&self) -> &[StructuredDataError] {
        &self.errors
    }

    fn top(&self, i: usize) -> StructuredItem<'_> {
        StructuredItem {
            data: self,
            top: i,
            value: &self.items[i].value,
        }
    }

    /// Every item of the type, at the top or inside another one (a `Product` in the `mainEntity` of a `WebPage`,
    /// the `Offer` items of a product), in the order of the page. The type is compared without the schema.org
    /// prefix and the case: `"product"` finds `"https://schema.org/Product"`, but not `"ProductGroup"`.
    pub fn find_all(&self, type_name: &str) -> Vec<StructuredItem<'_>> {
        let type_name = short_type(type_name);
        let mut found = Vec::new();
        for i in 0..self.items.len() {
            self.walk(&self.items[i].value, i, 0, &mut found, type_name);
        }
        found
    }

    /// The first item of the type, at the top or inside another one; None when there is none. See
    /// [`find_all`](Self::find_all).
    pub fn find(&self, type_name: &str) -> Option<StructuredItem<'_>> {
        self.find_all(type_name).into_iter().next()
    }

    /// The item with this `"@id"`, at the top or inside another one, as it is written (no address is made
    /// absolute). A reference (an object with only `"@id"`) does not count. None when there is none.
    pub fn find_by_id(&self, id: &str) -> Option<StructuredItem<'_>> {
        let ids = self.ids.get_or_init(|| {
            let mut ids = HashMap::new();
            let mut path = Vec::new();
            for i in 0..self.items.len() {
                index(&self.items[i].value, i, 0, &mut path, &mut ids);
            }
            ids
        });
        let (top, path) = ids.get(id)?;
        let mut value = &self.items[*top].value;
        for &step in path {
            value = match value {
                JsonValue::Array(a) => &a[step as usize],
                JsonValue::Object(o) => &o[step as usize].1,
                _ => unreachable!("a path into containers"),
            };
        }
        Some(StructuredItem {
            data: self,
            top: *top,
            value,
        })
    }

    fn walk<'a>(
        &'a self,
        v: &'a JsonValue,
        top: usize,
        depth: usize,
        found: &mut Vec<StructuredItem<'a>>,
        t: &str,
    ) {
        if depth > MAX_DEPTH {
            return;
        }
        match v {
            JsonValue::Array(a) => {
                for item in a {
                    self.walk(item, top, depth + 1, found, t);
                }
            }
            JsonValue::Object(o) => {
                if has_type(v, t) {
                    found.push(StructuredItem {
                        data: self,
                        top,
                        value: v,
                    });
                }
                for (name, value) in o {
                    if !skipped(name) {
                        self.walk(value, top, depth + 1, found, t);
                    }
                }
            }
            _ => {}
        }
    }
}

fn index(
    v: &JsonValue,
    top: usize,
    depth: usize,
    path: &mut Vec<u32>,
    ids: &mut HashMap<String, (usize, Vec<u32>)>,
) {
    if depth > MAX_DEPTH {
        return;
    }
    match v {
        JsonValue::Array(a) => {
            for (i, item) in a.iter().enumerate() {
                path.push(i as u32);
                index(item, top, depth + 1, path, ids);
                path.pop();
            }
        }
        JsonValue::Object(o) => {
            if let Some(id) = id_of(v) {
                if !is_reference(v) && !ids.contains_key(id) {
                    ids.insert(id.to_string(), (top, path.clone()));
                }
            }
            for (i, (name, value)) in o.iter().enumerate() {
                if skipped(name) {
                    continue;
                }
                path.push(i as u32);
                index(value, top, depth + 1, path, ids);
                path.pop();
            }
        }
        _ => {}
    }
}

/// "@graph" was opened into items of its own; "@context" holds no items.
fn skipped(name: &str) -> bool {
    name == "@context" || name == "@graph"
}

/// One item of the structured data of a page: a product, an offer, a breadcrumb list, an article, a person… with
/// its properties as the page wrote them.
///
/// [`value`](Self::value) is the item in the form of JSON-LD, whatever the source: an object with `"@type"`, maybe
/// `"@id"`, and its properties, where an item inside it is an object and a property given more than once is an
/// array.
///
/// Sites write the same thing in different ways: a price as `1990` or `"1990"`, one image as a string and several
/// as an array, a brand as `"Apple"` or `{"@type":"Brand","name":"Apple"}`. The `get_` methods take each of these:
/// a number and a string give the same [`get_string`](Self::get_string) and [`get_decimal`](Self::get_decimal),
/// an array gives its first value, and [`get_items`](Self::get_items) follows an `{"@id":...}` reference to the item
/// with that id. Read through them rather than through [`value`](Self::value).
///
/// Two items are equal when they are the same object of the same [`StructuredData`].
#[derive(Clone, Copy)]
pub struct StructuredItem<'a> {
    data: &'a StructuredData,
    top: usize,
    value: &'a JsonValue,
}

impl PartialEq for StructuredItem<'_> {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.data, other.data) && std::ptr::eq(self.value, other.value)
    }
}

impl Eq for StructuredItem<'_> {}

impl fmt::Debug for StructuredItem<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "StructuredItem({self})")
    }
}

/// The types and the id: "Product, Thing #p1", "(no type)".
impl fmt::Display for StructuredItem<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let types = self.types();
        if types.is_empty() {
            f.write_str("(no type)")?;
        } else {
            f.write_str(&types.join(", "))?;
        }
        if let Some(id) = self.id() {
            write!(f, " {id}")?;
        }
        Ok(())
    }
}

impl<'a> StructuredItem<'a> {
    /// The types (`"@type"`) without the schema.org prefix: `"https://schema.org/Product"` gives `"Product"`.
    /// Empty when the item has none. A type of another vocabulary is kept whole.
    pub fn types(&self) -> Vec<&'a str> {
        let mut list = Vec::new();
        match self.value.get("@type") {
            Some(JsonValue::String(s)) => {
                let t = short_type(s);
                if !t.is_empty() {
                    list.push(t);
                }
            }
            Some(JsonValue::Array(a)) => {
                for item in a {
                    if let JsonValue::String(s) = item {
                        let t = short_type(s);
                        if !t.is_empty() {
                            list.push(t);
                        }
                    }
                }
            }
            _ => {}
        }
        list
    }

    /// The `"@id"` as it is written, trimmed (often an address or `"#product"`); None when there is none.
    pub fn id(&self) -> Option<&'a str> {
        id_of(self.value)
    }

    /// Where the item was written.
    pub fn source(&self) -> StructuredDataSource {
        StructuredDataSource::JsonLd
    }

    /// Where its block starts in the page: the byte offset of `<script`. An item inside another one has the
    /// position of that one.
    pub fn position(&self) -> usize {
        self.data.items[self.top].position
    }

    /// The item as a JSON object, in the form of JSON-LD.
    pub fn value(&self) -> &'a JsonValue {
        self.value
    }

    /// Whether the item is of the type, compared without the schema.org prefix and the case. Only the type
    /// itself: a `NewsArticle` is not an `Article` here.
    pub fn is(&self, type_name: &str) -> bool {
        let t = short_type(type_name);
        self.types().iter().any(|x| equals_ignore_case(x, t))
    }

    /// Whether the item has the property, whatever its value.
    pub fn has(&self, property: &str) -> bool {
        self.value.get(property).is_some()
    }

    /// The value of the property as text: a string trimmed and with HTML entities decoded (sites put `&amp;amp;`
    /// and `&amp;nbsp;` into JSON), a number as it is written, true or false; the first one of an array; the
    /// `"@value"` of a value object. None when the property is missing, empty or an item.
    pub fn get_string(&self, property: &str) -> Option<Cow<'a, str>> {
        self.value.get(property).and_then(text)
    }

    /// Every value of the property as text (see [`get_string`](Self::get_string)): one for a single value, those of
    /// an array, none when missing.
    pub fn get_strings(&self, property: &str) -> Vec<Cow<'a, str>> {
        match self.value.get(property) {
            None => Vec::new(),
            Some(JsonValue::Array(a)) => a.iter().filter_map(text).collect(),
            Some(v) => text(v).into_iter().collect(),
        }
    }

    /// The value of the property as a number: a JSON number, or a string such as `"1990"`, `"1 990,50"` or
    /// `"1,990.50"` (spaces and the thousands separator are dropped). The first one of an array. None when the
    /// property is missing or is not a number.
    pub fn get_decimal(&self, property: &str) -> Option<Decimal> {
        self.value.get(property).and_then(number)
    }

    /// The value of the property as an address, made absolute against the address of the page when it has one: a
    /// string, or the `"url"`, `"contentUrl"` or `"@id"` of an item (an `ImageObject`). The first one of an array.
    /// None when missing.
    pub fn get_url(&self, property: &str) -> Option<Cow<'a, str>> {
        self.value.get(property).and_then(|v| self.url(v))
    }

    /// Every address of the property (see [`get_url`](Self::get_url)), such as all the images of a product.
    pub fn get_urls(&self, property: &str) -> Vec<Cow<'a, str>> {
        match self.value.get(property) {
            None => Vec::new(),
            Some(JsonValue::Array(a)) => a.iter().filter_map(|v| self.url(v)).collect(),
            Some(v) => self.url(v).into_iter().collect(),
        }
    }

    /// The first item of the property (see [`get_items`](Self::get_items)); None when there is none.
    pub fn get_item(&self, property: &str) -> Option<StructuredItem<'a>> {
        self.get_items(property).into_iter().next()
    }

    /// The items of the property: one for an object, those of an array. A reference (`{"@id":"#offer"}`) gives the
    /// item with that id on the page when there is one. Strings and numbers are not items: read them with
    /// [`get_string`](Self::get_string).
    pub fn get_items(&self, property: &str) -> Vec<StructuredItem<'a>> {
        match self.value.get(property) {
            Some(v @ JsonValue::Object(_)) => vec![self.item(v)],
            Some(JsonValue::Array(a)) => a
                .iter()
                .filter(|v| matches!(v, JsonValue::Object(_)))
                .map(|v| self.item(v))
                .collect(),
            _ => Vec::new(),
        }
    }

    fn item(&self, v: &'a JsonValue) -> StructuredItem<'a> {
        if is_reference(v) {
            if let Some(target) = id_of(v).and_then(|id| self.data.find_by_id(id)) {
                return target;
            }
        }
        StructuredItem {
            data: self.data,
            top: self.top,
            value: v,
        }
    }

    fn url(&self, v: &'a JsonValue) -> Option<Cow<'a, str>> {
        let url = match v {
            JsonValue::String(_) => text(v),
            JsonValue::Object(_) => self.object_url(v),
            JsonValue::Array(a) => a.iter().find_map(|item| match item {
                JsonValue::String(_) => text(item),
                JsonValue::Object(_) => self.object_url(item),
                _ => None,
            }),
            _ => None,
        }?;
        let Some(base) = &self.data.base else {
            return Some(url);
        };
        if is_absolute_link(&url) {
            return Some(url);
        }
        Some(match resolve(&url, base) {
            Some(resolved) => Cow::Owned(resolved),
            None => url,
        })
    }

    fn object_url(&self, mut v: &'a JsonValue) -> Option<Cow<'a, str>> {
        // {"@id":"#primaryimage"}: the address of the ImageObject with that id, not the id itself
        if is_reference(v) {
            if let Some(target) = id_of(v).and_then(|id| self.data.find_by_id(id)) {
                v = target.value;
            }
        }
        ["url", "contentUrl", "@id"]
            .iter()
            .find_map(|name| v.get(name).and_then(text))
    }
}

// ----- values -----

fn text(v: &JsonValue) -> Option<Cow<'_, str>> {
    match v {
        JsonValue::String(s) => {
            if s.is_empty() {
                return None;
            }
            let t: Cow<'_, str> = if s.contains('&') {
                match decode_html(s) {
                    Cow::Borrowed(b) => Cow::Borrowed(b.trim()),
                    Cow::Owned(o) => Cow::Owned(o.trim().to_string()),
                }
            } else {
                Cow::Borrowed(s.trim())
            };
            (!t.is_empty()).then_some(t)
        }
        JsonValue::Number(n) => Some(Cow::Borrowed(n)),
        JsonValue::Bool(true) => Some(Cow::Borrowed("true")),
        JsonValue::Bool(false) => Some(Cow::Borrowed("false")),
        JsonValue::Array(a) => a.iter().find_map(text),
        JsonValue::Object(_) => match v.get("@value") {
            Some(JsonValue::Object(_)) | None => None,
            Some(inner) => text(inner),
        },
        JsonValue::Null => None,
    }
}

fn number(v: &JsonValue) -> Option<Decimal> {
    match v {
        JsonValue::Number(n) => Decimal::parse_json(n),
        JsonValue::String(_) => text(v).and_then(|t| parse_number(&t)),
        JsonValue::Array(a) => a.iter().find_map(number),
        JsonValue::Object(_) => match v.get("@value") {
            Some(JsonValue::Object(_)) | None => None,
            Some(inner) => number(inner),
        },
        _ => None,
    }
}

/// "1990", "1 990,50", "1,990.50", "1.990,50", "-5": the separator that comes last is the decimal one.
pub(crate) fn parse_number(text: &str) -> Option<Decimal> {
    if text.is_empty() {
        return None;
    }
    let mut buffer: Vec<u8> = Vec::with_capacity(text.len());
    let (mut dots, mut commas) = (0, 0);
    let (mut last_dot, mut last_comma) = (0usize, 0usize);
    for c in text.chars() {
        if c.is_whitespace() || c == '\'' || c == '\u{2019}' {
            continue; // 1 990, 1'990, U+00A0, U+202F
        }
        match c {
            '.' => {
                dots += 1;
                last_dot = buffer.len();
            }
            ',' => {
                commas += 1;
                last_comma = buffer.len();
            }
            '0'..='9' => {}
            '-' | '+' if buffer.is_empty() => {}
            _ => return None,
        }
        buffer.push(c as u8);
    }

    // the decimal separator, or none
    let length = buffer.len();
    let point = if dots > 0 && commas > 0 {
        Some(last_dot.max(last_comma))
    } else if commas == 1 {
        // "1,990" is a thousand
        (length - last_comma - 1 != 3).then_some(last_comma)
    } else if dots == 1 {
        Some(last_dot)
    } else {
        None // "1,000,000", "1.000.000"
    };

    let mut written = String::with_capacity(length);
    for (i, &c) in buffer.iter().enumerate() {
        if c == b'.' || c == b',' {
            if Some(i) != point {
                continue;
            }
            written.push('.');
        } else {
            written.push(c as char);
        }
    }
    Decimal::parse_invariant(&written)
}

// ----- types and ids -----

/// The type without the schema.org prefix, trimmed.
fn short_type(t: &str) -> &str {
    let t = t.trim();
    for prefix in SCHEMA_PREFIXES {
        if let Some(rest) = strip_prefix_ignore_case(t, prefix) {
            return rest;
        }
    }
    t
}

/// A char as .NET's OrdinalIgnoreCase compares it: its simple upper case, but a char other than ASCII is never
/// equal to an ASCII one ('ſ' is not 's', 'ı' is not 'i').
fn case_key(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_uppercase();
    }
    let mut u = c.to_uppercase();
    match (u.next(), u.next()) {
        (Some(one), None) => {
            if one.is_ascii() {
                c
            } else {
                one
            }
        }
        // no single upper case (ß, ﬁ, ᾳ): its lower case, so that 'ᾳ' and 'ᾼ' are one
        _ => {
            let mut l = c.to_lowercase();
            match (l.next(), l.next()) {
                (Some(one), None) => one,
                _ => c,
            }
        }
    }
}

/// The prefixes are ASCII, and only ASCII is equal to ASCII.
fn strip_prefix_ignore_case<'s>(s: &'s str, prefix: &str) -> Option<&'s str> {
    let b = s.as_bytes();
    (b.len() >= prefix.len() && b[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes()))
        .then(|| &s[prefix.len()..])
}

fn equals_ignore_case(a: &str, b: &str) -> bool {
    if a.is_ascii() && b.is_ascii() {
        return a.eq_ignore_ascii_case(b);
    }
    a.chars().map(case_key).eq(b.chars().map(case_key))
}

/// Whether the object has the type (given short); compared without the prefix and the case.
fn has_type(v: &JsonValue, t: &str) -> bool {
    match v.get("@type") {
        Some(JsonValue::String(s)) => equals_ignore_case(short_type(s), t),
        Some(JsonValue::Array(a)) => a.iter().any(
            |item| matches!(item, JsonValue::String(s) if equals_ignore_case(short_type(s), t)),
        ),
        _ => false,
    }
}

fn id_of(v: &JsonValue) -> Option<&str> {
    match v.get("@id") {
        Some(JsonValue::String(s)) => {
            let t = s.trim();
            (!t.is_empty()).then_some(t)
        }
        _ => None,
    }
}

/// An object that only points to an item: `{"@id":"#product"}`.
fn is_reference(v: &JsonValue) -> bool {
    match v {
        JsonValue::Object(o) => !o.is_empty() && o.iter().all(|(n, _)| n == "@id"),
        _ => false,
    }
}

// ----- reading the page -----

impl Document {
    /// The JSON-LD of the page: the items of its `<script type="application/ld+json">` blocks, with the blocks that
    /// could not be read in [`StructuredData::errors`]. Give the document the URL of the page
    /// ([`Document::parse_with_url`]) to get absolute addresses from [`StructuredItem::get_url`].
    pub fn json_ld(&self) -> StructuredData {
        let mut items = Vec::new();
        let mut errors = Vec::new();
        for n in self.nodes() {
            if n.tag() != Some(Tag::SCRIPT) {
                continue;
            }
            let d = n.data();
            if d.inner_start <= 0 || d.inner_end < d.inner_start {
                continue;
            }
            if !is_json_ld(&n.attr("type")) {
                continue;
            }
            let text = clean(&self.source[d.inner_start as usize..d.inner_end as usize + 1]);
            if text.is_empty() {
                continue;
            }
            let position = d.start as usize;
            let (values, error) = read_block(text, false);
            if let Some(message) = error {
                errors.push(StructuredDataError {
                    source: StructuredDataSource::JsonLd,
                    position,
                    message,
                });
            }
            for v in values {
                add(v, position, &mut items, 0);
            }
        }
        StructuredData {
            items,
            errors,
            base: self.base.clone(),
            ids: OnceLock::new(),
        }
    }
}

/// "application/ld+json", in any case, with spaces or with parameters after a ';'.
fn is_json_ld(t: &str) -> bool {
    let t = match t.find(';') {
        Some(i) => &t[..i],
        None => t,
    };
    equals_ignore_case(t.trim(), "application/ld+json")
}

/// The block without what wraps the JSON: spaces, `<!-- -->`, CDATA, a trailing ';' or ','.
fn clean(mut t: &str) -> &str {
    loop {
        let length = t.len();
        t = t.trim();
        if let Some(rest) = t.strip_prefix("<!--") {
            t = rest;
        }
        if let Some(rest) = t.strip_suffix("-->") {
            t = rest;
        }
        if let Some(rest) = t.strip_prefix("<![CDATA[") {
            t = rest;
        }
        if let Some(rest) = t.strip_suffix("]]>") {
            t = rest;
        }
        // "//<![CDATA[" and "//]]>" are comments, which the reader skips
        t = t.trim_end_matches([' ', '\t', '\r', '\n', ';', ',']);
        if t.len() == length {
            return t;
        }
    }
}

/// The values of the block; when it cannot be read, those read before the mistake and its message.
fn read_block(text: &str, decoded: bool) -> (Vec<JsonValue>, Option<String>) {
    let mut values = Vec::new();
    let error = match read_values(text.as_bytes(), &mut values) {
        Ok(()) => return (values, None),
        Err(e) => e,
    };

    // raw line breaks and tabs in strings, \' and other escapes JSON does not have
    let mut partial = values;
    let repaired = repair(text);
    if let Some(r) = &repaired {
        let mut second = Vec::new();
        if read_values(r.as_bytes(), &mut second).is_ok() {
            return (second, None);
        }
        if second.len() > partial.len() {
            partial = second;
        }
    }

    // {...},{...}: objects with commas between them, as if in an array
    if text.starts_with('{') {
        let inner = repaired.as_deref().unwrap_or(text);
        let mut wrapped = String::with_capacity(inner.len() + 2);
        wrapped.push('[');
        wrapped.push_str(inner);
        wrapped.push(']');
        let mut third = Vec::new();
        if read_values(wrapped.as_bytes(), &mut third).is_ok() {
            return (third, None);
        }
    }

    // the whole block escaped as HTML: {&quot;@type&quot;:&quot;Product&quot;}
    if !decoded && partial.is_empty() && (text.contains("&quot;") || text.contains("&#34;")) {
        let html_decoded = decode_html(text);
        let (fourth, decoded_error) = read_block(clean(&html_decoded), true);
        if decoded_error.is_none() {
            return (fourth, None);
        }
        if !fourth.is_empty() {
            partial = fourth;
        }
    }
    (partial, Some(error))
}

/// The text with what breaks JSON inside strings put right: control chars (a line break, a tab) escaped, `\'` made
/// a plain quote, a backslash before a char that is no escape made a backslash of its own. None when there was
/// nothing to change.
fn repair(text: &str) -> Option<String> {
    let s = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(s.len() + 16);
    let mut in_string = false;
    let mut changed = false;
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        if !in_string {
            if c == b'"' {
                in_string = true;
            }
            out.push(c);
        } else if c == b'"' {
            in_string = false;
            out.push(c);
        } else if c == b'\\' {
            let next = s.get(i + 1).copied().unwrap_or(0);
            if matches!(next, b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') {
                out.push(c);
                out.push(next);
                i += 1;
            } else if next == b'u'
                && i + 5 < s.len()
                && s[i + 2..i + 6].iter().all(u8::is_ascii_hexdigit)
            {
                out.extend_from_slice(&s[i..i + 6]);
                i += 5;
            } else if next == b'\'' {
                out.push(b'\'');
                i += 1;
                changed = true;
            } else {
                out.extend_from_slice(b"\\\\");
                changed = true;
            }
        } else if c < b' ' {
            match c {
                b'\n' => out.extend_from_slice(b"\\n"),
                b'\r' => out.extend_from_slice(b"\\r"),
                b'\t' => out.extend_from_slice(b"\\t"),
                _ => out.extend_from_slice(format!("\\u{:04x}", c).as_bytes()),
            }
            changed = true;
        } else {
            out.push(c);
        }
        i += 1;
    }
    // only ASCII bytes were added or changed
    changed.then(|| String::from_utf8(out).expect("valid UTF-8"))
}

/// The items of a value: an object (or the items of its "@graph"), the objects of an array.
fn add(v: JsonValue, position: usize, items: &mut Vec<TopItem>, depth: usize) {
    match v {
        JsonValue::Array(a) => {
            if depth >= MAX_ARRAY_DEPTH {
                return;
            }
            for item in a {
                add(item, position, items, depth + 1);
            }
        }
        JsonValue::Object(ref o) => {
            if let Some(graph) = v.get("@graph") {
                // the object itself only when it is an item too: {"@context":...,"@graph":[...]} is not
                if v.get("@type").is_some() {
                    let graph = graph.clone();
                    items.push(TopItem { value: v, position });
                    if depth < MAX_ARRAY_DEPTH {
                        add(graph, position, items, depth + 1);
                    }
                } else if depth < MAX_ARRAY_DEPTH {
                    let JsonValue::Object(o) = v else {
                        unreachable!()
                    };
                    let graph = o
                        .into_iter()
                        .rev()
                        .find(|(n, _)| n == "@graph")
                        .map(|(_, g)| g)
                        .expect("has @graph");
                    add(graph, position, items, depth + 1);
                }
                return;
            }
            if o.iter().any(|(n, _)| n != "@context") {
                items.push(TopItem { value: v, position });
            }
        }
        _ => {}
    }
}
