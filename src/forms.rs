//! Forms: the form of a tag, and what a browser sends when it is submitted (the HTML form-submission rules).

use std::borrow::Cow;

use crate::css::has_attribute;
use crate::links::correct_link;
use crate::{any, attr, by, Document, Node, Tag};

/// A `<form>` and what a browser would send when it is submitted: [`Form::action`], [`Form::method`],
/// [`Form::enctype`] and the [`Form::fields`]. Get one with [`Node::form`] or [`Document::forms`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Form<'a> {
    node: Node<'a>,
}

impl<'a> Node<'a> {
    /// The form of the tag: the tag itself when it is a `<form>`; for a control with `form="id"` the form with that
    /// id; otherwise the nearest enclosing `<form>`. None when there is none.
    pub fn form(&self) -> Option<Form<'a>> {
        if self.data().key == Tag::FORM.0 as i16 {
            return Some(Form { node: *self });
        }
        owner(*self).map(|node| Form { node })
    }

    /// The forms inside the tag, in document order.
    pub fn forms(&self) -> Vec<Form<'a>> {
        self.find_all(by(Tag::FORM))
            .into_iter()
            .map(|node| Form { node })
            .collect()
    }
}

impl Document {
    /// All forms of the document, in document order.
    pub fn forms(&self) -> Vec<Form<'_>> {
        self.find_all(by(Tag::FORM))
            .into_iter()
            .map(|node| Form { node })
            .collect()
    }
}

impl<'a> Form<'a> {
    /// The `<form>` tag.
    pub fn node(&self) -> Node<'a> {
        self.node
    }

    /// The URL the form is sent to: the action attribute decoded and made absolute against the page URL (see
    /// [`Document::parse_with_url`]), or the page URL when the form has no action.
    pub fn action(&self) -> String {
        let doc = self.node.document();
        correct_link(
            self.node.attr_raw(attr::ACTION),
            &doc.url,
            doc.base.as_ref(),
        )
    }

    /// `"get"` (the default), `"post"` or `"dialog"`.
    pub fn method(&self) -> &'static str {
        match lower_trimmed(self.node, attr::METHOD).as_str() {
            "post" => "post",
            "dialog" => "dialog",
            _ => "get",
        }
    }

    /// `"application/x-www-form-urlencoded"` (the default), `"multipart/form-data"` or `"text/plain"`.
    pub fn enctype(&self) -> &'static str {
        match lower_trimmed(self.node, attr::ENCTYPE).as_str() {
            "multipart/form-data" => "multipart/form-data",
            "text/plain" => "text/plain",
            _ => "application/x-www-form-urlencoded",
        }
    }

    /// The controls of the form in document order: the `input`, `select`, `textarea` and `button` tags inside it,
    /// and those outside it that name it with `form="id"`.
    pub fn controls(&self) -> Vec<Node<'a>> {
        self.node
            .document()
            .nodes()
            .filter(|&n| is_control(n) && owner(n) == Some(self.node))
            .collect()
    }

    /// The name / value pairs a browser sends when the form is submitted, in document order ([`form_urlencoded`]
    /// writes them as a request body). As in a browser:
    ///
    /// - controls without a name and disabled ones (`disabled`, or inside `<fieldset disabled>`) are left out;
    /// - a checkbox or radio button is sent only when checked, with its value or `on`; of the radio buttons with one
    ///   name only the last checked one is;
    /// - a `select` sends its selected options; one without `multiple` sends its last selected option, or the first
    ///   option that is not disabled when none is selected; an option without a `value` sends its text;
    /// - a `textarea` sends its text; line breaks are sent as CR LF;
    /// - submit buttons are sent only as the submitter: pass the button that is "clicked" (an ASP.NET postback often
    ///   needs it); an image button sends `name.x=0` and `name.y=0`;
    /// - file inputs are left out.
    pub fn fields(&self, submitter: Option<Node<'_>>) -> Vec<(String, String)> {
        let controls = self.controls();
        let mut fields = Vec::with_capacity(controls.len());
        let is_submitter = |n: Node<'_>| submitter.is_some_and(|s| s == n);

        // radio buttons with one name: only the last checked one is checked
        let mut checked_radios: Vec<(Cow<'a, str>, Node<'a>)> = Vec::new();
        for &c in &controls {
            if is(c, Tag::INPUT) && input_type(c) == "radio" && has_attribute(c, "checked") {
                let name = c.attr(attr::NAME);
                match checked_radios.iter_mut().find(|(n, _)| *n == name) {
                    Some(entry) => entry.1 = c,
                    None => checked_radios.push((name, c)),
                }
            }
        }

        for &c in &controls {
            if is_disabled(c) {
                continue;
            }
            let name = c.attr(attr::NAME);
            let key = c.data().key;
            if key == Tag::INPUT.0 as i16 {
                let kind = input_type(c);
                match kind.as_str() {
                    "image" => {
                        if is_submitter(c) {
                            let (x, y) = if name.is_empty() {
                                ("x".to_string(), "y".to_string())
                            } else {
                                (format!("{name}.x"), format!("{name}.y"))
                            };
                            add(&mut fields, &x, "0");
                            add(&mut fields, &y, "0");
                        }
                    }
                    "submit" => {
                        if is_submitter(c) && !name.is_empty() {
                            add(&mut fields, &name, &c.attr(attr::VALUE));
                        }
                    }
                    "reset" | "button" | "file" => {}
                    "checkbox" | "radio" => {
                        if name.is_empty() || !has_attribute(c, "checked") {
                            continue;
                        }
                        if kind == "radio"
                            && !checked_radios.iter().any(|(n, r)| *n == name && *r == c)
                        {
                            continue;
                        }
                        let value = if has_attribute(c, "value") {
                            c.attr(attr::VALUE)
                        } else {
                            Cow::Borrowed("on")
                        };
                        add(&mut fields, &name, &value);
                    }
                    _ => {
                        if !name.is_empty() {
                            add(&mut fields, &name, &input_value(c, &kind));
                        }
                    }
                }
            } else if key == Tag::BUTTON.0 as i16 {
                if is_submitter(c) && !name.is_empty() && button_type(c) == "submit" {
                    add(&mut fields, &name, &c.attr(attr::VALUE));
                }
            } else if key == Tag::SELECT.0 as i16 {
                if !name.is_empty() {
                    add_selected(&mut fields, c, &name);
                }
            } else if key == Tag::TEXTAREA.0 as i16 && !name.is_empty() {
                add(&mut fields, &name, &textarea_value(c));
            }
        }
        fields
    }
}

impl std::fmt::Display for Form<'_> {
    /// `POST https://example.com/login`
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} {}",
            self.method().to_ascii_uppercase(),
            self.action()
        )
    }
}

/// Name / value pairs as an `application/x-www-form-urlencoded` body (`a=1&b=x+y`), in their order, as a browser
/// writes them: letters, digits and `*-._` as they are, a space as `+`, every other byte of the UTF-8 text as
/// `%XX`.
pub fn form_urlencoded<N: AsRef<str>, V: AsRef<str>>(fields: &[(N, V)]) -> String {
    let mut out = String::new();
    for (i, (name, value)) in fields.iter().enumerate() {
        if i > 0 {
            out.push('&');
        }
        urlencode(name.as_ref(), &mut out);
        out.push('=');
        urlencode(value.as_ref(), &mut out);
    }
    out
}

fn urlencode(s: &str, out: &mut String) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for &b in s.as_bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => {
                out.push('%');
                out.push(HEX[(b >> 4) as usize] as char);
                out.push(HEX[(b & 15) as usize] as char);
            }
        }
    }
}

/// The form owner of a tag, as a browser finds it (the form attribute first, then the nearest enclosing form).
fn owner(n: Node<'_>) -> Option<Node<'_>> {
    if is_control(n) && has_attribute(n, "form") {
        let id = n.attr(attr::FORM);
        if id.is_empty() {
            return None;
        }
        return n
            .document()
            .find(any().id(&id))
            .filter(|t| is(*t, Tag::FORM));
    }
    n.parent_matching(by(Tag::FORM))
}

#[inline]
fn is(n: Node<'_>, tag: Tag) -> bool {
    n.data().key == tag.0 as i16
}

fn is_control(n: Node<'_>) -> bool {
    let k = n.data().key;
    k == Tag::INPUT.0 as i16
        || k == Tag::SELECT.0 as i16
        || k == Tag::TEXTAREA.0 as i16
        || k == Tag::BUTTON.0 as i16
}

/// The attribute decoded, trimmed and in lower case.
fn lower_trimmed(n: Node<'_>, name: &str) -> String {
    n.attr(name).trim().to_lowercase()
}

fn input_type(input: Node<'_>) -> String {
    lower_trimmed(input, attr::TYPE)
}

fn button_type(button: Node<'_>) -> &'static str {
    match lower_trimmed(button, attr::TYPE).as_str() {
        "reset" => "reset",
        "button" => "button",
        _ => "submit",
    }
}

/// The value of an input as a browser sanitizes it: text fields drop line breaks, url and email also trim.
fn input_value<'a>(input: Node<'a>, kind: &str) -> Cow<'a, str> {
    let value = input.attr(attr::VALUE);
    match kind {
        "" | "text" | "search" | "tel" | "password" => strip_line_breaks(value),
        "url" | "email" => {
            let v = strip_line_breaks(value);
            Cow::Owned(
                v.trim_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\x0C' | '\r'))
                    .to_string(),
            )
        }
        "hidden" | "checkbox" | "radio" | "number" | "range" | "color" | "date" | "month"
        | "week" | "time" | "datetime-local" => value,
        // an unknown type is a text field
        _ => strip_line_breaks(value),
    }
}

fn strip_line_breaks(value: Cow<'_, str>) -> Cow<'_, str> {
    if value.contains(['\r', '\n']) {
        Cow::Owned(value.replace(['\r', '\n'], ""))
    } else {
        value
    }
}

/// The text of a textarea: character references decoded, a line break right after the start tag dropped.
fn textarea_value(textarea: Node<'_>) -> String {
    // the content as written (body() trims it), line breaks normalized to LF by the decoder
    let d = textarea.data();
    if d.inner_start <= 0 || d.inner_end <= 0 {
        return String::new();
    }
    let (from, to) = (d.inner_start as usize, d.inner_end as usize + 1);
    if from >= to {
        return String::new();
    }
    let raw = &textarea.document().source()[from..to];
    let text = crate::decode::decode(raw, false);
    match text.strip_prefix('\n') {
        Some(rest) => rest.to_string(),
        None => text.into_owned(),
    }
}

fn add_selected(fields: &mut Vec<(String, String)>, select: Node<'_>, name: &str) {
    let options = select.find_all(by(Tag::OPTION));
    if has_attribute(select, "multiple") {
        for &o in &options {
            if has_attribute(o, "selected") && !is_disabled_option(o) {
                add(fields, name, &option_value(o));
            }
        }
        return;
    }

    // one option at most: the last selected one; with none, a drop-down (display size 1) selects the first enabled one
    let mut chosen = options
        .iter()
        .rev()
        .find(|&&o| has_attribute(o, "selected"))
        .copied();
    if chosen.is_none() && display_size(select) == 1 {
        chosen = options.iter().find(|&&o| !is_disabled_option(o)).copied();
    }
    if let Some(o) = chosen {
        if !is_disabled_option(o) {
            add(fields, name, &option_value(o));
        }
    }
}

fn display_size(select: Node<'_>) -> i32 {
    match select.attr(attr::SIZE).trim().parse::<i32>() {
        Ok(size) if size > 0 => size,
        _ => 1,
    }
}

fn option_value<'a>(option: Node<'a>) -> Cow<'a, str> {
    if has_attribute(option, "value") {
        option.attr(attr::VALUE)
    } else {
        option.text()
    }
}

fn is_disabled_option(option: Node<'_>) -> bool {
    if has_attribute(option, "disabled") {
        return true;
    }
    option
        .parent()
        .is_some_and(|p| is(p, Tag::OPTGROUP) && has_attribute(p, "disabled"))
}

/// `disabled`, or inside a `<fieldset disabled>` but not inside the first `<legend>` of that fieldset.
fn is_disabled(control: Node<'_>) -> bool {
    if has_attribute(control, "disabled") {
        return true;
    }
    let mut child = control;
    let mut parent = control.parent();
    while let Some(p) = parent {
        if is(p, Tag::FIELDSET) && has_attribute(p, "disabled") {
            let legend = p.children().into_iter().find(|c| is(*c, Tag::LEGEND));
            if legend != Some(child) {
                return true;
            }
        }
        child = p;
        parent = p.parent();
    }
    false
}

/// A name / value pair with line breaks as CR LF, as a browser sends them.
fn add(fields: &mut Vec<(String, String)>, name: &str, value: &str) {
    fields.push((normalize_line_breaks(name), normalize_line_breaks(value)));
}

fn normalize_line_breaks(s: &str) -> String {
    if !s.contains(['\r', '\n']) {
        return s.to_string();
    }
    s.replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\n', "\r\n")
}
