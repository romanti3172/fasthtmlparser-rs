//! Sanitize(): the cases of the .NET SanitizerTests (known XSS vectors, URLs, styles, options, the API), the
//! sanitizer part of ArticleAndSanitizerHardeningTests (linear time on hostile markup) and a check of random broken
//! markup: the result, read again, has only allowed tags and attributes, and sanitizing it again changes nothing.

use std::time::{Duration, Instant};

use crate::tests_markdown::{read_fixture, FIXTURES};
use crate::{by, html_to_text, sanitize_html, sanitize_html_with, Document, SanitizeOptions, Tag};

fn s(html: &str) -> String {
    sanitize_html(html)
}

const KNOWN_CASES: &[(&str, &str)] = &[
    ("<script>alert(1)</script>hello", "hello"),
    ("<img src=x onerror=alert(1)>", "<img src=\"x\">"),
    ("<a href=\"javascript:alert(1)\">x</a>", "<a>x</a>"),
    ("<a href=\"JaVaScRiPt:alert(1)\">x</a>", "<a>x</a>"),
    ("<a href=\"jav&#x09;ascript:alert(1)\">x</a>", "<a>x</a>"),
    ("<a href=\"jav&#x0A;ascript:alert(1)\">x</a>", "<a>x</a>"),
    ("<a href=\" &#14; javascript:alert(1)\">x</a>", "<a>x</a>"),
    ("<a href=\"java script:alert(1)\">x</a>", "<a>x</a>"),
    ("<a href=\"&#106;&#97;&#118;&#97;&#115;&#99;&#114;&#105;&#112;&#116;&#58;alert(1)\">x</a>", "<a>x</a>"),
    ("<a href=\"vbscript:msgbox(1)\">x</a>", "<a>x</a>"),
    ("<a href=\"data:text/html;base64,PHNjcmlwdD5hbGVydCgxKTwvc2NyaXB0Pg==\">x</a>", "<a>x</a>"),
    ("<svg><style><img src=x onerror=alert(1)></style></svg>", ""),
    ("<svg onload=alert(1)><circle r=1></circle></svg>after", "after"),
    ("<math><mtext><table><mglyph><style><img src=x onerror=alert(1)>", ""),
    ("<noscript><p title=\"</noscript><img src=x onerror=alert(1)>\"></noscript>", ""),
    ("<template><img src=x onerror=1></template>t", "t"),
    ("<title><img src=x onerror=alert(1)></title><style>*{}</style><xmp><script>alert(1)</script></xmp>", ""),
    ("<iframe src=\"https://evil\"></iframe><iframe srcdoc=\"<script>alert(1)</script>\"></iframe>x", "x"),
    ("<form action=\"x\"><input name=a><button>Go</button></form>after", "after"),
    ("<object data=\"x.swf\"></object><embed src=\"x.swf\">e", "e"),
    ("<base href=\"https://evil/\"><meta http-equiv=\"refresh\" content=\"0;url=javascript:alert(1)\"><link rel=stylesheet href=x>", ""),
    ("<div onmouseover=\"alert(1)\" ONCLICK=x OnFocus=y>t</div>", "<div>t</div>"),
    ("<img src=1 alt=\"x`onerror=alert(1)`\">", "<img src=\"1\" alt=\"x`onerror=alert(1)`\">"),
    ("<img src=\"a\" alt='\"><script>alert(1)</script>'>", "<img src=\"a\" alt=\"&quot;&gt;&lt;script&gt;alert(1)&lt;/script&gt;\">"),
    ("<p title=\"a\nb\" title=\"second\">x</p>", "<p title=\"a\nb\">x</p>"),
    ("<!-- <img src=x onerror=alert(1)> -->c", "c"),
    ("<![CDATA[<img src=x onerror=alert(1)>]]>d", "<img src=\"x\">]]&gt;d"),
    ("a < b > c &amp; &lt;script&gt; &copy; &nbsp;x", "a &lt; b &gt; c &amp; &lt;script&gt; © &nbsp;x"),
    ("<b>unclosed <i>tags", "<b>unclosed <i>tags</i></b>"),
    ("<b><i>bold italic</b> rest</i>", "<b><i>bold italic</i></b> rest"),
    ("<p>one<p>two", "<p>one</p><p>two</p>"),
    ("<ul><li>a<li>b</ul>", "<ul><li>a</li><li>b</li></ul>"),
    ("<table><tr><td>1<td>2</table>", "<table><tr><td>1</td><td>2</td></tr></table>"),
    ("<font color=red face=x size=1>red</font> <center>c</center>", "<font color=\"red\" face=\"x\" size=\"1\">red</font> <center>c</center>"),
    ("<x-widget>custom</x-widget>", "custom"),
    ("<img src=\"x\" <script>", ""),
    ("text <img src=x onerror=alert(1)", "text "),
    ("</p></div>stray end tags</b>", "stray end tags"),
    ("<br/><hr/><wbr>", "<br><hr><wbr>"),
    ("<div/>x", "<div></div>x"),
];

#[test]
fn known_cases() {
    let mut failed = Vec::new();
    for &(html, expected) in KNOWN_CASES {
        let got = s(html);
        if got != expected {
            failed.push(format!(
                "{html:?}\n  got:      {got:?}\n  expected: {expected:?}"
            ));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn urls_relative_and_allowed_schemes_stay() {
    assert_eq!(
        s("<a href=\"/rel/path\">r</a><a href=#top>h</a><a href=?q=1>q</a><a href=\"mailto:a@b.c\">m</a>\
           <a href=\"tel:+123\">t</a><a href=\"https://ok.com/a?b=1&amp;c=2\">ok</a>"),
        "<a href=\"/rel/path\">r</a><a href=\"#top\">h</a><a href=\"?q=1\">q</a><a href=\"mailto:a@b.c\">m</a>\
         <a href=\"tel:+123\">t</a><a href=\"https://ok.com/a?b=1&amp;c=2\">ok</a>"
    );
}

#[test]
fn urls_are_made_absolute_with_the_page_url() {
    let doc = Document::parse_with_url(
        "<a href=\"../x?a=1&amp;b=2\">x</a><img src=\"i.png\" srcset=\"s.png 1x, //cdn.example.com/b.png 2x\">",
        "https://example.com/blog/post/",
    );
    assert_eq!(
        doc.sanitize(),
        "<a href=\"https://example.com/blog/x?a=1&amp;b=2\">x</a><img src=\"https://example.com/blog/post/i.png\" \
         srcset=\"https://example.com/blog/post/s.png 1x, https://cdn.example.com/b.png 2x\">"
    );
    let relative = SanitizeOptions {
        absolute_urls: false,
        ..SanitizeOptions::default()
    };
    assert_eq!(
        doc.sanitize_with(&relative),
        "<a href=\"../x?a=1&amp;b=2\">x</a><img src=\"i.png\" srcset=\"s.png 1x, //cdn.example.com/b.png 2x\">"
    );
}

#[test]
fn srcset_loses_only_the_bad_candidates() {
    assert_eq!(
        s("<img srcset=\"a.png 1x, javascript:alert(1) 2x, b.png 3x\">"),
        "<img srcset=\"a.png 1x, b.png 3x\">"
    );
    assert_eq!(s("<img srcset=\"javascript:alert(1) 2x\">"), "<img>");
}

#[test]
fn data_images_only_when_allowed() {
    let html = "<img src=\"data:image/png;base64,iVBORw0KGgo=\"><img src=\"data:image/svg+xml;base64,PHN2Zz4=\">";
    assert_eq!(s(html), "<img><img>");
    let options = SanitizeOptions {
        allow_data_images: true,
        ..SanitizeOptions::default()
    };
    assert_eq!(
        sanitize_html_with(html, &options),
        "<img src=\"data:image/png;base64,iVBORw0KGgo=\"><img>"
    );
}

#[test]
fn styles_keep_only_plain_allowed_declarations() {
    assert_eq!(
        s("<p style=\"color:red;background:url(javascript:alert(1));width:expression(alert(1));font-family: 'Times New Roman';position:fixed\">s</p>"),
        "<p style=\"color: red; font-family: 'Times New Roman'\">s</p>"
    );
    assert_eq!(
        s("<p style=\"color:\\72 ed; behavior:url(x.htc); -moz-binding:url(x)\">s</p>"),
        "<p>s</p>"
    );
    assert_eq!(s("<p style=\"color: red /* */\">s</p>"), "<p>s</p>");
    assert_eq!(
        s("<p style=\"background-image: image-set('x.png' 1x)\">s</p>"),
        "<p>s</p>"
    );
    let mut without_style = SanitizeOptions::default();
    without_style.allowed_attributes.remove("style");
    assert_eq!(
        sanitize_html_with("<p style=\"color:red\">s</p>", &without_style),
        "<p>s</p>"
    );
    // a font name in another script is plain; .NET's OrdinalIgnoreCase finds "ımage" (dotless i) as "image"
    assert_eq!(
        s("<p style=\"font-family: Шрифт\">s</p>"),
        "<p style=\"font-family: Шрифт\">s</p>"
    );
    assert_eq!(s("<p style=\"font-family: ımage\">s</p>"), "<p>s</p>");
}

#[test]
fn attributes_first_of_the_same_name_is_kept_in_lower_case() {
    assert_eq!(
        s("<div ID=a id=b class=c CLASS=d>t</div>"),
        "<div id=\"a\" class=\"c\">t</div>"
    );
}

#[test]
fn options_change_what_is_kept() {
    let mut options = SanitizeOptions {
        allow_data_attributes: true,
        link_rel: Some("nofollow noopener".into()),
        ..SanitizeOptions::default()
    };
    options.allowed_tags.insert("iframe".into());
    options.allowed_attributes.insert("allowfullscreen".into());
    options.allowed_tags.remove("b");
    assert_eq!(
        sanitize_html_with(
            "<iframe src=\"https://www.youtube.com/embed/x\" allowfullscreen srcdoc=\"<b>\"></iframe><b>bold</b>\
             <span data-id=7 onclick=x>s</span><a href=/x rel=author>l</a><a rel=author>no href</a>",
            &options
        ),
        "<iframe src=\"https://www.youtube.com/embed/x\" allowfullscreen></iframe>bold<span data-id=\"7\">s</span>\
         <a href=\"/x\" rel=\"nofollow noopener\">l</a><a>no href</a>"
    );

    // what is removed with its content keeps its text when it is taken out of the set
    let mut keep_text = SanitizeOptions::default();
    keep_text.removed_with_content.remove("button");
    assert_eq!(sanitize_html_with("<button>Go</button>", &keep_text), "Go");

    // names in the sets are matched without regard to case
    let mut upper = SanitizeOptions::default();
    upper.allowed_tags.insert("IFRAME".into());
    upper.removed_with_content.remove("iframe");
    upper.allowed_schemes.insert("FTP".into());
    assert_eq!(
        sanitize_html_with("<IFrame src='FTP://x/y'></IFrame>", &upper),
        "<iframe src=\"FTP://x/y\"></iframe>"
    );
}

#[test]
fn forbidden_tags_are_never_written_even_when_allowed() {
    let mut options = SanitizeOptions::default();
    for tag in [
        "script",
        "style",
        "svg",
        "math",
        "template",
        "noscript",
        "xmp",
        "plaintext",
        "base",
        "meta",
        "link",
    ] {
        options.allowed_tags.insert(tag.into());
    }
    options.allowed_attributes.insert("onclick".into());
    options.allowed_attributes.insert("srcdoc".into());
    assert_eq!(
        sanitize_html_with(
            "<script>alert(1)</script><style>p{}</style><svg><g></g></svg><p onclick=x srcdoc=y>x</p>",
            &options
        ),
        "<p>x</p>"
    );
}

#[test]
fn a_tag_gives_the_tag_with_its_content_a_document_all_of_it() {
    let doc = Document::parse(
        "<html><body><div id=a onclick=x><p>one</p><script>x</script></div><p>two</p></body></html>",
    );
    assert_eq!(
        doc.find(by(Tag::DIV)).unwrap().sanitize(),
        "<div id=\"a\"><p>one</p></div>"
    );
    assert_eq!(doc.sanitize(), "<div id=\"a\"><p>one</p></div><p>two</p>");
    assert_eq!(sanitize_html(""), "");
    assert_eq!(Document::parse("").sanitize(), "");
}

#[test]
fn xml_declaration_does_not_turn_off_the_html_rules() {
    assert_eq!(
        s("\u{FEFF} <?xml version=\"1.0\"?><p>a<div>b</div>"),
        "\u{FEFF} <p>a</p><div>b</div>"
    );
}

#[test]
fn the_sanitized_fixture_pages_keep_their_text() {
    for (path, url) in FIXTURES {
        let doc = Document::parse_with_url(read_fixture(path), url);
        let sanitized = doc.sanitize();

        // what a browser shows of the page is still there; only the text of buttons and other form controls is not
        let before = doc
            .find(by(Tag::BODY))
            .map_or(0, |b| b.text().chars().count());
        let after = html_to_text(&sanitized).chars().count();
        assert!(
            after as f64 >= before as f64 * 0.8,
            "{path}: {after} of {before}"
        );
        check(&sanitized, path);
        assert_eq!(sanitize_html(&sanitized), sanitized, "not stable: {path}");
    }
}

// ----- random markup -----

const PIECES: &[&str] = &[
    "<p>",
    "</p>",
    "<div class=\"a\">",
    "</div>",
    "<b>",
    "</b>",
    "<i>",
    "</i>",
    "<a href=\"/x\">",
    "<a href=\"javascript:alert(1)\">",
    "<a href=\"jav&#x09;ascript:1\">",
    "<a href=\"  JAVASCRIPT:1\">",
    "</a>",
    "<img src=x onerror=alert(1)>",
    "<img src=\"data:text/html,x\">",
    "<script>alert(1)</script>",
    "<script>",
    "</script>",
    "<style>b{}</style>",
    "<svg><a href=javascript:1>s</a></svg>",
    "<math><mi>x</mi><style><img src=x onerror=1></style></math>",
    "<table>",
    "<tr>",
    "<td>",
    "</td>",
    "</table>",
    "<ul>",
    "<li>",
    "</ul>",
    "<!--",
    "-->",
    "<!-- c -->",
    "<![CDATA[",
    "]]>",
    "<noscript>",
    "</noscript>",
    "<template>",
    "</template>",
    "<textarea>",
    "</textarea>",
    "<title>",
    "</title>",
    "<xmp>",
    "</xmp>",
    "<iframe src=x>",
    "</iframe>",
    "<form>",
    "<input value=\"x\">",
    "<select><option>o</select>",
    "<p title=\"",
    "\">",
    "'",
    "\"",
    "<",
    ">",
    "&",
    "&lt;",
    "&gt;",
    "&amp;",
    "&quot;",
    "&#60;",
    "&#x3c;",
    "text",
    " ",
    "\n",
    "<span style=\"color:red;background:url(x)\">",
    "<span style=\"x:expression(1)\">",
    "</span>",
    "<p onclick=\"x\">",
    "<div/>",
    "<br/>",
    "<x-y>",
    "</x-y>",
    "<!doctype html>",
    "<base href=x>",
    "<meta charset=x>",
    "<plaintext>",
    "<object data=x>",
    "</object>",
    "<a href=\"&#106;avascript:1\">",
    "<img srcset=\"a 1x, javascript:1 2x\">",
    "<p/onclick=1>",
    "<img/src=x/onerror=1>",
    "<a href=x id=a id=b ID=c>",
    "<IMG SRC=x ONERROR=1>",
    "</",
    "<!",
    "<?xml x?>",
    "<h1>",
    "</h1>",
    "<blockquote>",
    "</blockquote>",
    "<code>",
    "</code>",
];

/// What the parser reads in the result has only allowed tags and attributes, and no URL or style that could run
/// anything. (The .NET test reads the result with AngleSharp; here the crate's own parser reads it.)
fn check(sanitized: &str, input: &str) {
    let tags = SanitizeOptions::DEFAULT_TAGS;
    let attributes = SanitizeOptions::DEFAULT_ATTRIBUTES;
    let doc = Document::parse(sanitized);
    for i in 0..doc.nodes.len() {
        let node = doc.at(i);
        let name = node.name();
        assert!(
            tags.contains(&name),
            "<{name}> from: {input:?}\n=> {sanitized:?}"
        );
        for a in node.attributes() {
            let n = a.name.as_ref();
            assert!(attributes.contains(&n), "{n} on <{name}> from: {input:?}");
            assert!(!n.starts_with("on"), "{n} from: {input:?}");
            if matches!(n, "href" | "src" | "cite" | "srcset") {
                let compact: String = a
                    .value
                    .chars()
                    .filter(|&c| c > ' ')
                    .collect::<String>()
                    .to_lowercase();
                assert!(
                    !compact.contains("javascript:")
                        && !compact.contains("vbscript:")
                        && !compact.starts_with("data:"),
                    "{n}={:?} from: {input:?}",
                    a.value
                );
            }
            if n == "style" {
                let v = a.value.to_lowercase();
                assert!(
                    !v.contains("url") && !v.contains("expression") && !v.contains('\\'),
                    "style={:?} from: {input:?}",
                    a.value
                );
            }
        }
    }
}

/// xorshift64*: the same cases on every run, no dependency.
struct Random(u64);

impl Random {
    fn next(&mut self, n: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) as usize % n
    }
}

#[test]
fn random_markup_gives_only_what_is_allowed_and_a_second_pass_changes_nothing() {
    // FHP_FUZZ_CASES and FHP_FUZZ_SEED run a longer check locally
    let cases = std::env::var("FHP_FUZZ_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3000);
    let seed = std::env::var("FHP_FUZZ_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(20261122u64);
    let mut random = Random(seed | 1);
    let mut html = String::new();
    for _ in 0..cases {
        html.clear();
        for _ in 0..1 + random.next(24) {
            html.push_str(PIECES[random.next(PIECES.len())]);
        }
        let once = s(&html);
        check(&once, &html);
        assert_eq!(s(&once), once, "not stable: {html:?}");
    }
}

// ----- hostile markup -----

const MANY: usize = 100_000;

fn hostile() -> Vec<(&'static str, String)> {
    let r = |s: &str, n: usize| s.repeat(n);
    vec![
        ("deep divs", r("<div>", MANY) + "text, with commas" + &r("</div>", MANY)),
        ("deep divs with line breaks", r("<div>x<br>", MANY / 4) + &r("</div>", MANY / 4)),
        (
            "deep headings",
            "<title>A title of the page here</title>".to_string() + &r("<h2>", MANY) + "x" + &r("</h2>", MANY),
        ),
        ("deep bylines", r("<div class=\"author\">", MANY) + "x" + &r("</div>", MANY)),
        (
            "deep articles",
            r("<article>", MANY / 4) + &r("text of an article, long enough to count. ", 10) + &r("</article>", MANY / 4),
        ),
        ("deep spans", r("<span>", MANY) + "x"),
        ("unclosed paragraphs", r("<p>a", MANY)),
        ("unclosed list items", "<ul>".to_string() + &r("<li>a", MANY)),
        ("unclosed cells", r("<table><tr><td>a", MANY / 4)),
        ("cells out of tables", r("<p><td><div>a", MANY / 4)),
        ("unclosed fonts", r("<font>a", MANY)),
        (
            "many paragraphs",
            "<div>".to_string()
                + &r("<div class=\"x\"><p>Some text, with commas, long enough to count as a paragraph.</p></div>", MANY / 4)
                + "</div>",
        ),
    ]
}

/// Before 1.8.1 the .NET sanitizer looked through all the open elements at every block: 6 s for 100,000 nested
/// divs (1 MB). Milliseconds when linear; the limit is far above that, for a slow CI runner.
#[test]
fn hostile_markup_is_read_in_linear_time() {
    for (name, markup) in hostile() {
        let doc = Document::parse(format!("<html><body>{markup}</body></html>"));
        let started = Instant::now();
        let sanitized = doc.sanitize();
        let took = started.elapsed();
        assert!(took < Duration::from_secs(5), "{name}: {took:?}");
        assert_eq!(sanitize_html(&sanitized), sanitized, "{name}");
    }
}
