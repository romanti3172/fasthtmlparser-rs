//! A small JSON value and reader for the JSON-LD blocks of a page. The reader takes and refuses exactly what
//! System.Text.Json's `Utf8JsonReader` does with the options of the .NET version (trailing commas allowed,
//! comments skipped, a depth of 64 at most, several values one after another, no NaN or Infinity), and keeps what a
//! `JsonElement` keeps: numbers as they are written, the order of the properties and repeated properties.

use std::fmt;

/// A JSON value as the page wrote it: numbers keep their text ("1.50", "1e3"), objects keep the order of their
/// properties and a property that is written twice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JsonValue {
    /// `null`.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// A number, as it is written in the page.
    Number(String),
    /// A string, with its escapes decoded.
    String(String),
    /// An array.
    Array(Vec<JsonValue>),
    /// An object: its properties in the order of the page, repeated ones included.
    Object(Vec<(String, JsonValue)>),
}

impl JsonValue {
    /// The value of the property of an object; the last one when the name is written more than once (as
    /// `JsonElement.TryGetProperty`). None for a missing property and for a value that is not an object.
    pub fn get(&self, name: &str) -> Option<&JsonValue> {
        match self {
            JsonValue::Object(properties) => properties
                .iter()
                .rev()
                .find(|(n, _)| n == name)
                .map(|(_, v)| v),
            _ => None,
        }
    }

    /// The text of a string; None for any other value.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            JsonValue::String(s) => Some(s),
            _ => None,
        }
    }

    /// The text of a number as it is written; None for any other value.
    pub fn as_number_text(&self) -> Option<&str> {
        match self {
            JsonValue::Number(s) => Some(s),
            _ => None,
        }
    }

    /// The value of `true` or `false`; None for any other value.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            JsonValue::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// The values of an array; None for any other value.
    pub fn as_array(&self) -> Option<&[JsonValue]> {
        match self {
            JsonValue::Array(a) => Some(a),
            _ => None,
        }
    }

    /// The properties of an object in the order of the page; None for any other value.
    pub fn as_object(&self) -> Option<&[(String, JsonValue)]> {
        match self {
            JsonValue::Object(o) => Some(o),
            _ => None,
        }
    }

    /// Whether the value is `null`.
    pub fn is_null(&self) -> bool {
        matches!(self, JsonValue::Null)
    }
}

/// The value as compact JSON: no spaces, numbers as written, the properties in their order.
impl fmt::Display for JsonValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut out = String::new();
        write_value(self, &mut out);
        f.write_str(&out)
    }
}

fn write_value(v: &JsonValue, out: &mut String) {
    match v {
        JsonValue::Null => out.push_str("null"),
        JsonValue::Bool(true) => out.push_str("true"),
        JsonValue::Bool(false) => out.push_str("false"),
        JsonValue::Number(n) => out.push_str(n),
        JsonValue::String(s) => write_string(s, out),
        JsonValue::Array(a) => {
            out.push('[');
            for (i, item) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_value(item, out);
            }
            out.push(']');
        }
        JsonValue::Object(o) => {
            out.push('{');
            for (i, (name, item)) in o.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_string(name, out);
                out.push(':');
                write_value(item, out);
            }
            out.push('}');
        }
    }
}

fn write_string(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

// ----- the reader -----

const MAX_DEPTH: usize = 64;

/// Reads the values of a text one after another (`{...}{...}`, `{...} {...}`), as `Utf8JsonReader` with
/// `AllowMultipleValues`. The values read before a mistake are in `values` when the result is an error.
pub(crate) fn read_values(text: &[u8], values: &mut Vec<JsonValue>) -> Result<(), String> {
    let mut r = Reader { s: text, i: 0 };
    loop {
        r.skip_space_and_comments()?;
        if r.i >= r.s.len() {
            return Ok(());
        }
        let v = r.value(0)?;
        values.push(v);
    }
}

struct Reader<'a> {
    s: &'a [u8],
    i: usize,
}

impl Reader<'_> {
    fn error(&self, what: &str) -> String {
        format!("{what} BytePosition: {}.", self.i)
    }

    fn invalid(&self, after: &str) -> String {
        match self.s.get(self.i) {
            Some(&b) => self.error(&format!("{} is {after}.", show(b))),
            None => self.error("Expected a value, but instead reached end of data."),
        }
    }

    /// Spaces and comments, as `JsonCommentHandling.Skip` reads them.
    fn skip_space_and_comments(&mut self) -> Result<(), String> {
        loop {
            self.skip_space();
            if self.s.get(self.i) != Some(&b'/') {
                return Ok(());
            }
            match self.s.get(self.i + 1) {
                Some(b'/') => {
                    // to the end of the line; U+2028 and U+2029 are not allowed in it
                    let mut j = self.i + 2;
                    while j < self.s.len() && self.s[j] != b'\n' && self.s[j] != b'\r' {
                        if self.s[j] == 0xE2
                            && self.s.get(j + 1) == Some(&0x80)
                            && matches!(self.s.get(j + 2), Some(0xA8 | 0xA9))
                        {
                            self.i = j;
                            return Err(self.error("Found invalid line or paragraph separator character while reading a comment."));
                        }
                        j += 1;
                    }
                    self.i = j;
                }
                Some(b'*') => match memchr::memmem::find(&self.s[self.i + 2..], b"*/") {
                    Some(k) => self.i += 2 + k + 2,
                    None => {
                        self.i = self.s.len();
                        return Err(
                            self.error("Expected end of comment, but instead reached end of data.")
                        );
                    }
                },
                _ => return Err(self.invalid("an invalid start of a value")),
            }
        }
    }

    #[inline]
    fn skip_space(&mut self) {
        while let Some(&b) = self.s.get(self.i) {
            if !matches!(b, b' ' | b'\t' | b'\n' | b'\r') {
                break;
            }
            self.i += 1;
        }
    }

    fn value(&mut self, depth: usize) -> Result<JsonValue, String> {
        match self.s.get(self.i) {
            Some(b'{') => self.object(depth + 1),
            Some(b'[') => self.array(depth + 1),
            Some(b'"') => Ok(JsonValue::String(self.string()?)),
            Some(b't') => self.literal(b"true", JsonValue::Bool(true)),
            Some(b'f') => self.literal(b"false", JsonValue::Bool(false)),
            Some(b'n') => self.literal(b"null", JsonValue::Null),
            Some(b'-' | b'0'..=b'9') => self.number(),
            _ => Err(self.invalid("an invalid start of a value")),
        }
    }

    fn literal(&mut self, word: &[u8], v: JsonValue) -> Result<JsonValue, String> {
        if self.s[self.i..].starts_with(word) {
            self.i += word.len();
            Ok(v)
        } else {
            Err(self.error(&format!(
                "'{}' is an invalid JSON literal.",
                String::from_utf8_lossy(&self.s[self.i..(self.i + word.len()).min(self.s.len())])
            )))
        }
    }

    fn number(&mut self) -> Result<JsonValue, String> {
        let start = self.i;
        let s = self.s;
        let mut i = self.i;
        if s[i] == b'-' {
            i += 1;
        }
        let digits = |i: &mut usize| {
            let from = *i;
            while *i < s.len() && s[*i].is_ascii_digit() {
                *i += 1;
            }
            *i - from
        };
        match s.get(i) {
            Some(b'0') => {
                i += 1;
                if s.get(i).is_some_and(|b| b.is_ascii_digit()) {
                    self.i = i;
                    return Err(self.error("Invalid leading zero before a digit."));
                }
            }
            Some(b'1'..=b'9') => {
                digits(&mut i);
            }
            _ => {
                self.i = i;
                return Err(self.expected_digit());
            }
        }
        if s.get(i) == Some(&b'.') {
            i += 1;
            if digits(&mut i) == 0 {
                self.i = i;
                return Err(self.expected_digit());
            }
        }
        if matches!(s.get(i), Some(b'e' | b'E')) {
            i += 1;
            if matches!(s.get(i), Some(b'+' | b'-')) {
                i += 1;
            }
            if digits(&mut i) == 0 {
                self.i = i;
                return Err(self.expected_digit());
            }
        }
        self.i = i;
        // a number ends at a delimiter
        if let Some(&b) = s.get(i) {
            if !matches!(b, b',' | b'}' | b']' | b' ' | b'\t' | b'\n' | b'\r' | b'/') {
                return Err(self.invalid("an invalid end of a number"));
            }
        }
        // only ASCII digits and signs
        Ok(JsonValue::Number(
            String::from_utf8(s[start..i].to_vec()).expect("ASCII"),
        ))
    }

    fn expected_digit(&self) -> String {
        match self.s.get(self.i) {
            Some(&b) => self.error(&format!(
                "Expected a digit ('0'-'9'), but instead found {}.",
                show(b)
            )),
            None => self.error("Expected a digit ('0'-'9'), but instead reached end of data."),
        }
    }

    fn string(&mut self) -> Result<String, String> {
        let s = self.s;
        let mut i = self.i + 1;
        let start = i;
        // the common case: no escapes
        while i < s.len() {
            let b = s[i];
            if b == b'"' {
                self.i = i + 1;
                return Ok(String::from_utf8_lossy(&s[start..i]).into_owned());
            }
            if b == b'\\' || b < 0x20 {
                break;
            }
            i += 1;
        }
        let mut out: Vec<u8> = Vec::with_capacity(i - start + 16);
        out.extend_from_slice(&s[start..i]);
        let mut pending_high: Option<u32> = None; // a high surrogate waiting for its low half
        loop {
            let Some(&b) = s.get(i) else {
                self.i = i;
                return Err(self.error("Expected end of string, but instead reached end of data."));
            };
            // a high surrogate not followed by an escaped low one
            let next_is_unicode_escape = b == b'\\' && s.get(i + 1) == Some(&b'u');
            if !next_is_unicode_escape && pending_high.take().is_some() {
                push_char(&mut out, '\u{FFFD}');
            }
            match b {
                b'"' => {
                    self.i = i + 1;
                    return Ok(String::from_utf8(out)
                        .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()));
                }
                b'\\' => {
                    let Some(&e) = s.get(i + 1) else {
                        self.i = i + 1;
                        return Err(
                            self.error("Expected end of string, but instead reached end of data.")
                        );
                    };
                    let c = match e {
                        b'"' => b'"',
                        b'\\' => b'\\',
                        b'/' => b'/',
                        b'b' => 0x08,
                        b'f' => 0x0C,
                        b'n' => b'\n',
                        b'r' => b'\r',
                        b't' => b'\t',
                        b'u' => {
                            let mut code = 0u32;
                            for k in 0..4 {
                                match s.get(i + 2 + k) {
                                    Some(&h) if h.is_ascii_hexdigit() => {
                                        code = code * 16 + (h as char).to_digit(16).expect("hex")
                                    }
                                    other => {
                                        self.i = i + 2 + k;
                                        return Err(match other {
                                            Some(&h) => self.error(&format!("{} is not a hex digit following '\\u' within a JSON string.", show(h))),
                                            None => self.error("Expected end of string, but instead reached end of data."),
                                        });
                                    }
                                }
                            }
                            i += 6;
                            match code {
                                0xD800..=0xDBFF => {
                                    if pending_high.replace(code).is_some() {
                                        push_char(&mut out, '\u{FFFD}');
                                    }
                                }
                                0xDC00..=0xDFFF => match pending_high.take() {
                                    Some(h) => {
                                        let c = 0x10000 + ((h - 0xD800) << 10) + (code - 0xDC00);
                                        push_char(
                                            &mut out,
                                            char::from_u32(c).expect("a surrogate pair"),
                                        );
                                    }
                                    None => push_char(&mut out, '\u{FFFD}'),
                                },
                                _ => {
                                    if pending_high.take().is_some() {
                                        push_char(&mut out, '\u{FFFD}');
                                    }
                                    push_char(
                                        &mut out,
                                        char::from_u32(code).expect("not a surrogate"),
                                    );
                                }
                            }
                            continue;
                        }
                        other => {
                            self.i = i + 1;
                            return Err(self.error(&format!(
                                "{} is an invalid escapable character within a JSON string.",
                                show(other)
                            )));
                        }
                    };
                    out.push(c);
                    i += 2;
                }
                b if b < 0x20 => {
                    self.i = i;
                    return Err(self.error(&format!("'0x{b:02X}' is invalid within a JSON string. The string should be correctly escaped.")));
                }
                _ => {
                    // a run of plain bytes
                    let from = i;
                    i += 1;
                    while i < s.len() && s[i] != b'"' && s[i] != b'\\' && s[i] >= 0x20 {
                        i += 1;
                    }
                    out.extend_from_slice(&s[from..i]);
                }
            }
        }
    }

    fn array(&mut self, depth: usize) -> Result<JsonValue, String> {
        if depth > MAX_DEPTH {
            return Err(self.error(&format!("The maximum configured depth of {MAX_DEPTH} has been exceeded. Cannot read next JSON array.")));
        }
        self.i += 1;
        let mut items = Vec::new();
        self.skip_space_and_comments()?;
        if self.s.get(self.i) == Some(&b']') {
            self.i += 1;
            return Ok(JsonValue::Array(items));
        }
        loop {
            items.push(self.value(depth)?);
            self.skip_space_and_comments()?;
            match self.s.get(self.i) {
                Some(b',') => {
                    self.i += 1;
                    self.skip_space_and_comments()?;
                    if self.s.get(self.i) == Some(&b']') {
                        self.i += 1;
                        return Ok(JsonValue::Array(items));
                    }
                }
                Some(b']') => {
                    self.i += 1;
                    return Ok(JsonValue::Array(items));
                }
                None => {
                    return Err(
                        self.error("Expected depth to be zero at the end of the JSON payload.")
                    )
                }
                Some(_) => {
                    return Err(
                        self.invalid("invalid after a value. Expected either ',', '}', or ']'")
                    )
                }
            }
        }
    }

    fn object(&mut self, depth: usize) -> Result<JsonValue, String> {
        if depth > MAX_DEPTH {
            return Err(self.error(&format!("The maximum configured depth of {MAX_DEPTH} has been exceeded. Cannot read next JSON object.")));
        }
        self.i += 1;
        let mut properties = Vec::new();
        self.skip_space_and_comments()?;
        if self.s.get(self.i) == Some(&b'}') {
            self.i += 1;
            return Ok(JsonValue::Object(properties));
        }
        loop {
            if self.s.get(self.i) != Some(&b'"') {
                return Err(match self.s.get(self.i) {
                    None => self.error("Expected depth to be zero at the end of the JSON payload."),
                    Some(_) => self.invalid("an invalid start of a property name. Expected a '\"'"),
                });
            }
            let name = self.string()?;
            // spaces only: a comment between the name and ':' is an error in Utf8JsonReader
            self.skip_space();
            if self.s.get(self.i) != Some(&b':') {
                return Err(match self.s.get(self.i) {
                    None => self.error("Expected depth to be zero at the end of the JSON payload."),
                    Some(_) => self.invalid("invalid after a property name. Expected a ':'"),
                });
            }
            self.i += 1;
            self.skip_space_and_comments()?;
            let v = self.value(depth)?;
            properties.push((name, v));
            self.skip_space_and_comments()?;
            match self.s.get(self.i) {
                Some(b',') => {
                    self.i += 1;
                    self.skip_space_and_comments()?;
                    if self.s.get(self.i) == Some(&b'}') {
                        self.i += 1;
                        return Ok(JsonValue::Object(properties));
                    }
                }
                Some(b'}') => {
                    self.i += 1;
                    return Ok(JsonValue::Object(properties));
                }
                None => {
                    return Err(
                        self.error("Expected depth to be zero at the end of the JSON payload.")
                    )
                }
                Some(_) => {
                    return Err(
                        self.invalid("invalid after a value. Expected either ',', '}', or ']'")
                    )
                }
            }
        }
    }
}

fn push_char(out: &mut Vec<u8>, c: char) {
    let mut buf = [0u8; 4];
    out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
}

fn show(b: u8) -> String {
    if (0x20..0x7F).contains(&b) {
        format!("'{}'", b as char)
    } else {
        format!("'0x{b:02X}'")
    }
}
