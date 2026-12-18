//! Attributes and forms: the cases of the .NET CoreApiTests (Attributes) and FormTests. Where the .NET tests compare
//! with AngleSharp's form submission, the expected fields are written out here (as the HTML standard and browsers
//! submit them).

use std::fs;
use std::path::Path;

use crate::{by, by_name, form_urlencoded, Document, Tag};

fn show(fields: &[(String, String)]) -> String {
    fields
        .iter()
        .map(|(n, v)| format!("{n}={v}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn fields_of(html: &str) -> String {
    let doc = Document::parse(html);
    let form = doc.find(by(Tag::FORM)).unwrap().form().unwrap();
    show(&form.fields(None))
}

#[test]
fn attributes_names_values_bodies() {
    let doc = Document::parse(
        r#"<A HREF="/x?a=1&amp;b=2" Data-Id=5 title='It&#39;s' disabled ID=1 id=2 empty="">x</A>"#,
    );
    let attributes = doc.find(by(Tag::A)).unwrap().attributes();

    let names: Vec<&str> = attributes.iter().map(|a| a.name.as_ref()).collect();
    assert_eq!(
        names,
        ["href", "data-id", "title", "disabled", "id", "empty"]
    );
    let values: Vec<&str> = attributes.iter().map(|a| a.value.as_ref()).collect();
    assert_eq!(values, ["/x?a=1&b=2", "5", "It's", "", "1", ""]);

    assert_eq!(attributes[0].body(), "/x?a=1&amp;b=2");
    assert!(!attributes[3].has_value());
    assert!(attributes[5].has_value());
    assert_eq!(attributes[1].to_string(), r#"data-id="5""#);
    assert_eq!(attributes[3].to_string(), "disabled");
}

#[test]
fn attributes_empty_for_non_elements() {
    let doc = Document::parse("<!DOCTYPE html><!-- <b id=1> --><p>x</p>");
    assert!(doc.find(by(Tag::DOCTYPE)).unwrap().attributes().is_empty());
    assert!(doc.find(by(Tag::COMMENT)).unwrap().attributes().is_empty());
    assert!(doc.find(by(Tag::P)).unwrap().attributes().is_empty());
}

#[test]
fn form_action_method_enctype() {
    let doc = Document::parse_with_url(
        r#"<form id="f" action="/login?next=%2F&amp;x=1" method="POST"><input name="a" value="1"></form>
<form><input name="b"></form>"#,
        "https://example.com/account/page",
    );
    let forms = doc.forms();
    assert_eq!(forms.len(), 2);

    assert_eq!(forms[0].action(), "https://example.com/login?next=%2F&x=1");
    assert_eq!(forms[0].method(), "post");
    assert_eq!(forms[0].enctype(), "application/x-www-form-urlencoded");
    assert_eq!(
        forms[0].to_string(),
        "POST https://example.com/login?next=%2F&x=1"
    );

    assert_eq!(forms[1].action(), "https://example.com/account/page");
    assert_eq!(forms[1].method(), "get");

    // a control gives its form
    assert_eq!(
        doc.find(by(Tag::INPUT)).unwrap().form().unwrap().node(),
        forms[0].node()
    );
    // no <body> in this page, and a tag outside every form has none
    assert!(doc.find(by(Tag::BODY)).and_then(|n| n.form()).is_none());
}

#[test]
fn tag_outside_forms_has_none() {
    let doc = Document::parse("<div><p>x</p></div><form><span>y</span></form>");
    assert!(doc.find(by(Tag::P)).unwrap().form().is_none());
    assert_eq!(
        doc.find(by(Tag::SPAN)).unwrap().form().unwrap().node(),
        doc.find(by(Tag::FORM)).unwrap()
    );
}

#[test]
fn fields_asp_net_postback() {
    let doc = Document::parse_with_url(
        r#"<form method="post" action="./Default.aspx" id="form1">
  <input type="hidden" name="__VIEWSTATE" id="__VIEWSTATE" value="/wEPDwUK&#43;LTk=" />
  <input type="hidden" name="__EVENTVALIDATION" value="abc" />
  <input type="text" name="txtSearch" value="phone" />
  <input type="submit" name="btnSearch" value="Search" />
  <input type="submit" name="btnClear" value="Clear" />
</form>"#,
        "https://example.com/app/Default.aspx",
    );
    let form = doc.find(by(Tag::FORM)).unwrap().form().unwrap();
    assert_eq!(form.action(), "https://example.com/app/Default.aspx");

    assert_eq!(
        show(&form.fields(None)),
        "__VIEWSTATE=/wEPDwUK+LTk= __EVENTVALIDATION=abc txtSearch=phone"
    );

    let button = doc.find(by(Tag::INPUT).attr("name", "btnSearch"));
    assert_eq!(
        show(&form.fields(button)),
        "__VIEWSTATE=/wEPDwUK+LTk= __EVENTVALIDATION=abc txtSearch=phone btnSearch=Search"
    );
    assert_eq!(
        form_urlencoded(&form.fields(button)),
        "__VIEWSTATE=%2FwEPDwUK%2BLTk%3D&__EVENTVALIDATION=abc&txtSearch=phone&btnSearch=Search"
    );
}

#[test]
fn fields_rules() {
    let html = r#"<form id="f">
  <input name="noValue"><input value="no name"><input name="off" disabled value="x">
  <input type="checkbox" name="c1" checked><input type="checkbox" name="c2" value="yes" checked>
  <input type="checkbox" name="c3" value="no">
  <input type="radio" name="r" value="1" checked><input type="radio" name="r" value="2" checked>
  <select name="s1"><option disabled>a<option value="b">B</select>
  <select name="s2"><option>a<option selected>  b  c  <option selected>d</select>
  <select name="s3" multiple><option selected>a<option>b<option selected value="c">C</select>
  <select name="s4" size="3"><option>a</select>
  <select name="s5"><optgroup disabled><option selected>a</optgroup></select>
  <textarea name="t">
line1
line2 &amp; more</textarea>
  <fieldset disabled><legend><input name="inLegend" value="1"></legend><input name="inFieldset" value="2"></fieldset>
  <input type="file" name="file"><input type="reset" name="reset"><button name="b">B</button>
</form>
<input name="outside" value="o" form="f"><input name="other" value="x" form="missing">"#;
    assert_eq!(
        fields_of(html),
        "noValue= c1=on c2=yes r=2 s1=b s2=d s3=a s3=c t=line1\r\nline2 & more inLegend=1 outside=o"
    );

    // a control naming a missing form has none
    let doc = Document::parse(html);
    assert!(doc
        .find(by(Tag::INPUT).attr("name", "other"))
        .unwrap()
        .form()
        .is_none());
}

/// The snippets the .NET tests check against AngleSharp: the fields without a submitter.
#[test]
fn fields_snippets() {
    let cases = [
        (
            r#"<form method="post"><input name="a" value="1"><input type="hidden" name="h" value="x&amp;y"><input name="sp" value="a b+c"></form>"#,
            "a=1 h=x&y sp=a b+c",
        ),
        (
            r#"<form method="post"><input type="checkbox" name="c" checked><input type="checkbox" name="c" value="2" checked><input type="checkbox" name="d"></form>"#,
            "c=on c=2",
        ),
        (
            r#"<form method="post"><input type="radio" name="r" value="1" checked><input type="radio" name="r" value="2"><input type="radio" name="q" value="x" checked><input type="radio" name="q" value="y" checked></form>"#,
            "r=1 q=y",
        ),
        (
            r#"<form method="post"><select name="s"><option>one<option>two</select><select name="t"><option value="1">x<option value="2" selected>y</select></form>"#,
            "s=one t=2",
        ),
        (
            r#"<form method="post"><select name="m" multiple><option selected>a<option>b<option selected>c</select><select name="e"></select></form>"#,
            "m=a m=c",
        ),
        (
            r#"<form method="post"><select name="d"><option disabled>a<option>b</select><select name="g"><optgroup label="x" disabled><option>a</optgroup><option>b</select></form>"#,
            "d=b g=b",
        ),
        (
            r#"<form method="post"><select name="z" size="4"><option>a<option>b</select><select name="w"><option selected disabled>a<option>b</select></form>"#,
            "",
        ),
        (
            "<form method=\"post\"><textarea name=\"t\">  first&lt;b&gt;</textarea><textarea name=\"u\">\nx\r\ny</textarea></form>",
            "t=  first<b> u=x\r\ny",
        ),
        (
            r#"<form method="post"><fieldset disabled><input name="a" value="1"><legend><input name="b" value="2"></legend></fieldset><fieldset><input name="c" disabled value="3"><input name="d" value="4"></fieldset></form>"#,
            "b=2 d=4",
        ),
        (
            r#"<form method="post"><fieldset disabled><legend>t</legend><legend><input name="second" value="1"></legend></fieldset></form>"#,
            "",
        ),
        (
            r#"<form method="post"><input name="a" value="1" form="nowhere"><input name="b" value="2"></form>"#,
            "b=2",
        ),
        (
            r#"<form method="post"><input type="submit" name="s" value="Go"><input type="image" name="i"><input type="file" name="f"><button name="b" value="v">B</button><input type="reset" name="r" value="R"></form>"#,
            "",
        ),
        (
            r#"<form method="post"><input type="weird" name="w" value="v"><input name="ünï" value="значение"><input type="number" name="n" value="5"></form>"#,
            "w=v ünï=значение n=5",
        ),
    ];
    for (html, want) in cases {
        let page = format!("<!DOCTYPE html><html><body>{html}</body></html>");
        assert_eq!(fields_of(&page), want, "{html}");
    }
}

/// Each submitter of the snippet with buttons: only that one is sent.
#[test]
fn fields_with_submitter() {
    let doc = Document::parse(
        r#"<form method="post"><input type="submit" name="s" value="Go"><input type="image" name="i"><input type="file" name="f"><button name="b" value="v">B</button><input type="reset" name="r" value="R"><input type="image"><button type="button" name="x">X</button></form>"#,
    );
    let form = doc.forms()[0];
    let got: Vec<String> = form
        .controls()
        .into_iter()
        .map(|c| show(&form.fields(Some(c))))
        .collect();
    assert_eq!(got, ["s=Go", "i.x=0 i.y=0", "", "b=v", "", "x=0 y=0", ""]);

    // a submitter of another form is not sent
    let other = Document::parse(
        r#"<form><input name="a" value="1"></form><form><input type="submit" name="s"></form>"#,
    );
    let forms = other.forms();
    let submit = other.find(by(Tag::INPUT).attr("type", "submit"));
    assert_eq!(show(&forms[0].fields(submit)), "a=1");
}

/// Where AngleSharp 1.x differs from the HTML standard and browsers, checked against the standard.
#[test]
fn fields_as_the_standard_says() {
    // value sanitization: text fields drop line breaks; email and url also trim whitespace
    assert_eq!(
        fields_of(
            r#"<form><input type="email" name="e" value="  a@b.c  "><input type="url" name="u" value=" http://x/ "><input name="t" value="a&#10;b"></form>"#
        ),
        "e=a@b.c u=http://x/ t=ab"
    );

    // line breaks are sent as CR LF in every value, not only in a textarea
    assert_eq!(
        fields_of(r#"<form><input type="hidden" name="h" value="l1&#10;l2"></form>"#),
        "h=l1\r\nl2"
    );

    // a control outside the form with form="id" belongs to it
    assert_eq!(
        fields_of(
            r#"<form id="f"><input name="in" value="1"></form><input name="out" value="2" form="f"><textarea name="ta" form="f">x</textarea>"#
        ),
        "in=1 out=2 ta=x"
    );

    // an empty name is left out; so is an <input type=button>, which is never a submitter
    assert_eq!(
        fields_of(
            r#"<form><input name="" value="nameless"><input type="button" name="x" value="X"><input name="n" value="5"></form>"#
        ),
        "n=5"
    );
}

#[test]
fn fields_login_page() {
    let html = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/quotes/login.html"),
    )
    .unwrap();
    let doc = Document::parse_with_url(html, "https://quotes.toscrape.com/login");
    let form = doc.find(by(Tag::FORM)).unwrap().form().unwrap();
    let fields = form.fields(None);
    assert!(fields
        .iter()
        .any(|(n, v)| n == "csrf_token" && v.len() > 10));
    let names: Vec<&str> = fields.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["csrf_token", "username", "password"]);
    assert_eq!(form.method(), "post");
    assert_eq!(form.action(), "https://quotes.toscrape.com/login");
}

#[test]
fn form_urlencoded_as_a_browser() {
    let fields = [("a b", "x+y&z=1"), ("ünï", "*-._~!")];
    assert_eq!(
        form_urlencoded(&fields),
        "a+b=x%2By%26z%3D1&%C3%BCn%C3%AF=*-._%7E%21"
    );
    assert_eq!(form_urlencoded::<&str, &str>(&[]), "");
    // custom tags and by_name work as form members too
    let doc = Document::parse(r#"<my-form><form><input name="a"></form></my-form>"#);
    assert_eq!(doc.find(by_name("my-form")).unwrap().forms().len(), 1);
}
