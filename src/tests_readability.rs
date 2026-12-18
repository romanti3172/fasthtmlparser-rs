//! `Document::article()` and `is_probably_readable()`: the .NET conformance data (tools/conformance/Features.cs:
//! `probablyReadable` and `article` of every feature page, and `Article()` of the 130 test pages of Mozilla
//! Readability), and the tests of ArticleTests.cs, ArticleAndSanitizerHardeningTests.cs and
//! SanitizerAndReadabilityPackageTests.cs.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::{
    html_to_article, html_to_text, is_probably_readable, sanitize_html, Article, Document,
};

/// The page URL the .NET dump uses for the feature pages and for the Mozilla pages (tools/conformance/Features.cs).
const PAGE_URL: &str = "https://Example.com:443/catalog/page-1.html?sort=asc#top";
const ARTICLE_URL: &str = "http://fakehost/test/page.html";

const SETS: [(&str, &str); 2] = [
    (
        "testdata/conformance/input",
        "testdata/features/expected-conformance",
    ),
    ("testdata/features/input", "testdata/features/expected"),
];

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn json_files(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    v.sort();
    v
}

/// What Features.cs writes for an article, in the same shape.
fn dump(article: Option<&Article>) -> Value {
    match article {
        None => Value::Null,
        Some(a) => json!({
            "title": a.title,
            "byline": a.byline,
            "excerpt": a.excerpt,
            "siteName": a.site_name,
            "publishedTime": a.published_time,
            "image": a.image,
            "language": a.language,
            "content": a.content,
            "textContent": a.text_content(),
            "length": a.length(),
        }),
    }
}

fn clip(s: &str) -> String {
    if s.len() <= 600 {
        return s.to_string();
    }
    let mut end = 600;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &s[..end])
}

/// The fields that differ, with where the strings part.
fn differences(want: &Value, got: &Value) -> Vec<String> {
    let mut out = Vec::new();
    match (want, got) {
        (Value::Object(w), Value::Object(g)) => {
            for (field, wv) in w {
                let gv = g.get(field).unwrap_or(&Value::Null);
                if wv == gv || field == "length" {
                    continue;
                }
                match (wv.as_str(), gv.as_str()) {
                    (Some(ws), Some(gs)) => {
                        let at = ws
                            .char_indices()
                            .zip(gs.chars())
                            .find(|((_, a), b)| a != b)
                            .map_or(ws.len().min(gs.len()), |((i, _), _)| i);
                        let from = at.saturating_sub(80);
                        let from = (0..=from)
                            .rev()
                            .find(|&i| ws.is_char_boundary(i) && gs.is_char_boundary(i))
                            .unwrap_or(0);
                        out.push(format!(
                            "{field} at {at}:\n    want ...{}\n    got  ...{}",
                            clip(&ws[from..]),
                            clip(&gs[from..])
                        ));
                    }
                    _ => out.push(format!(
                        "{field}: want {} got {}",
                        clip(&wv.to_string()),
                        clip(&gv.to_string())
                    )),
                }
            }
        }
        _ => out.push(format!(
            "article: want {} got {}",
            clip(&want.to_string()),
            clip(&got.to_string())
        )),
    }
    out
}

/// Whether the article is the expected one. .NET's `Length` is the length of `TextContent` with its line breaks as
/// `Environment.NewLine`, which the dump writes as "\n": the data made on Windows counts "\r\n". The port's
/// `length()` is that of its "\n" lines; both are taken.
fn same_article(want: &Value, got: &Value) -> bool {
    if want == got {
        return true;
    }
    let (Value::Object(w), Value::Object(g)) = (want, got) else {
        return false;
    };
    let lines = g["textContent"]
        .as_str()
        .map_or(0, |t| t.matches('\n').count()) as u64;
    w.iter().all(|(field, wv)| {
        let gv = &g[field.as_str()];
        wv == gv || field == "length" && wv.as_u64() == gv.as_u64().map(|n| n + lines)
    })
}

#[test]
fn article_and_probably_readable_as_dotnet() {
    let (mut pages, mut articles) = (0, 0);
    let mut failed = Vec::new();
    for (input, expected) in SETS {
        for file in json_files(&root().join(expected)) {
            let name = file.file_stem().unwrap().to_string_lossy().into_owned();
            let source = fs::read(root().join(input).join(format!("{name}.html"))).unwrap();
            let want: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
            let doc = Document::parse_with_url(String::from_utf8(source).unwrap(), PAGE_URL);
            pages += 1;

            let mut problems = Vec::new();
            let readable = doc.is_probably_readable();
            if want["probablyReadable"] != json!(readable) {
                problems.push(format!(
                    "probablyReadable: want {} got {readable}",
                    want["probablyReadable"]
                ));
            }
            let article = doc.article();
            if article.is_some() {
                articles += 1;
            }
            let got = dump(article.as_ref());
            if !same_article(&want["article"], &got) {
                problems.extend(differences(&want["article"], &got));
            }
            if !problems.is_empty() {
                failed.push(format!("{expected}/{name}: {}", problems.join("\n  ")));
            }
        }
    }
    eprintln!(
        "{pages} pages, {articles} articles, {} differ",
        failed.len()
    );
    assert!(
        failed.is_empty(),
        "{} pages differ:\n{}",
        failed.len(),
        failed.join("\n")
    );
}

/// The 130 test pages of Mozilla Readability (github.com/mozilla/readability, test/test-pages; Apache License 2.0)
/// are not in this repository. To check against them, clone that repository and set FHP_READABILITY_PAGES to its
/// test/test-pages folder (CI does). Every page must give what .NET gives (testdata/features/expected-articles).
#[test]
fn mozilla_test_pages_as_dotnet() {
    let Some(dir) = std::env::var_os("FHP_READABILITY_PAGES")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
    else {
        eprintln!("FHP_READABILITY_PAGES is not set: the Mozilla test pages are not checked");
        return;
    };
    let expected = json_files(&root().join("testdata/features/expected-articles"));
    assert_eq!(expected.len(), 130);
    let mut failed = Vec::new();
    for file in &expected {
        let name = file.file_stem().unwrap().to_string_lossy().into_owned();
        let source = fs::read_to_string(dir.join(&name).join("source.html"))
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let want: Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
        let doc = Document::parse_with_url(source, ARTICLE_URL);
        let mut problems = Vec::new();
        let readable = doc.is_probably_readable();
        if want["probablyReadable"] != json!(readable) {
            problems.push(format!(
                "probablyReadable: want {} got {readable}",
                want["probablyReadable"]
            ));
        }
        let got = dump(doc.article().as_ref());
        if !same_article(&want["article"], &got) {
            problems.extend(differences(&want["article"], &got));
        }
        if !problems.is_empty() {
            failed.push(format!("{name}: {}", problems.join("\n  ")));
        }
    }
    eprintln!("{} Mozilla pages, {} differ", expected.len(), failed.len());
    assert!(
        failed.is_empty(),
        "{} pages differ:\n{}",
        failed.len(),
        failed.join("\n")
    );
}

// ----- ArticleTests.cs -----

const PARAGRAPH: &str = "The quick brown fox jumps over the lazy dog, again and again, while the reporters watch, take notes, and ask \
whether the dog will ever wake up, which, as everyone knows, it never does before noon.";

fn page(head: &str, body: &str) -> String {
    format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8">{head}</head><body>{body}</body></html>"#
    )
}

fn news_body() -> String {
    [
        r#"<nav class="menu"><ul><li><a href="/">Home</a></li><li><a href="/news">News</a></li><li><a href="/sport">Sport</a></li></ul></nav>"#,
        r#"<div class="sidebar"><h3>Popular</h3><ul><li><a href="/a">Another story people read</a></li><li><a href="/b">And one more story</a></li></ul></div>"#,
        r#"<div id="main"><article class="post">"#,
        "<h1>Foxes and dogs: a story of a long morning</h1>",
        r#"<p class="byline">By <a rel="author" href="/authors/jane">Jane Doe</a></p>"#,
        &format!("<p>{PARAGRAPH}</p>"),
        r#"<p style="color:red" onclick="track()">A second paragraph, with <a href="/more">a link</a> and <b>bold</b> text, "#,
        "long enough to count as a paragraph of the story and not as a caption, as the rules say.</p>",
        r#"<img data-src="/img/fox.jpg" src="data:image/gif;base64,R0lGODlhAQABAAAAACw=" alt="A fox">"#,
        "<script>var tracking = 1;</script>",
        &format!("<p>{PARAGRAPH} {PARAGRAPH}</p>"),
        r#"<div class="share-buttons"><a href="https://twitter.com/share">Tweet</a> <a href="https://facebook.com/share">Share</a></div>"#,
        "<p hidden>A hidden paragraph that a reader does not see, so it is not a part of the article that is shown.</p>",
        "</article></div>",
        r#"<div id="comments"><h3>Comments</h3><p>First! What a great story about a fox, I loved every word of it, really.</p></div>"#,
        r#"<footer class="footer"><p>Copyright 2026 Example News. All rights reserved. Terms of use and privacy policy.</p></footer>"#,
    ]
    .concat()
}

#[test]
fn the_article_is_the_story_without_the_rest_of_the_page() {
    let html = page(
        "<title>Foxes and dogs: a story of a long morning | Example News</title>",
        &news_body(),
    );
    let article = Document::parse_with_url(html, "https://news.example.com/2026/11/foxes")
        .article()
        .unwrap();

    let text = article.text_content();
    assert!(text.contains("The quick brown fox jumps over the lazy dog"));
    assert!(text.contains("A second paragraph"));
    for not_article in [
        "Home",
        "Popular",
        "First!",
        "Copyright",
        "tracking",
        "hidden paragraph",
        "Tweet",
    ] {
        assert!(!text.contains(not_article), "{not_article} in: {text}");
    }

    // clean HTML: no scripts, handlers, styles, classes; the links and the lazy image absolute
    let content = article.content.to_ascii_lowercase();
    for bad in ["onclick", "style=", "class=", "<script"] {
        assert!(!content.contains(bad), "{content}");
    }
    assert!(article
        .content
        .contains(r#"<a href="https://news.example.com/more">a link</a>"#));
    assert!(article
        .content
        .contains(r#"<img src="https://news.example.com/img/fox.jpg" alt="A fox">"#));
    let markdown = article.markdown();
    assert!(
        markdown.contains("[a link](https://news.example.com/more)"),
        "{markdown}"
    );
    assert!(
        markdown.contains("![A fox](https://news.example.com/img/fox.jpg)"),
        "{markdown}"
    );

    assert_eq!(
        article.title.as_deref(),
        Some("Foxes and dogs: a story of a long morning")
    );
    assert_eq!(article.byline.as_deref(), Some("By Jane Doe")); // the text of the byline element, as Readability takes it
    assert_eq!(article.language.as_deref(), Some("en"));
    assert_eq!(
        article.length(),
        article.text_content().encode_utf16().count()
    );
    assert!(article
        .excerpt
        .as_deref()
        .unwrap()
        .starts_with("The quick brown fox"));
}

#[test]
fn metadata_from_json_ld_comes_first() {
    let json_ld = r#"<script type="application/ld+json">{"@context":"https://schema.org","@graph":[{"@type":"WebSite","name":"Site"},{"@type":"NewsArticle","headline":"Foxes and dogs","author":[{"@type":"Person","name":"Jane Doe"},{"name":"John Roe"}],"datePublished":"2026-11-20T08:00:00Z","description":"What the fox did.","publisher":{"name":"Example News"},"image":{"@type":"ImageObject","url":"/img/lead.jpg"}}]}</script>"#;
    let meta = r#"<meta property="og:title" content="OG title"><meta property="og:site_name" content="OG site"><meta name="author" content="Meta Author"><meta property="og:image" content="https://cdn.example.com/og.jpg">"#;
    let html = page(
        &format!("<title>Page title</title>{json_ld}{meta}"),
        &news_body(),
    );
    let article = Document::parse_with_url(html, "https://news.example.com/2026/11/foxes")
        .article()
        .unwrap();

    assert_eq!(article.title.as_deref(), Some("Foxes and dogs"));
    assert_eq!(article.byline.as_deref(), Some("Jane Doe, John Roe"));
    assert_eq!(article.excerpt.as_deref(), Some("What the fox did."));
    assert_eq!(article.site_name.as_deref(), Some("Example News"));
    assert_eq!(
        article.published_time.as_deref(),
        Some("2026-11-20T08:00:00Z")
    );
    assert_eq!(
        article.image.as_deref(),
        Some("https://news.example.com/img/lead.jpg")
    );
}

#[test]
fn metadata_from_json_ld_references_leave_it_to_the_meta_tags_yoast() {
    // Yoast gives the author, the publisher and the image as {"@id"} references into the graph. They are not
    // followed, as in Readability: the publisher is the company, not the site, and the "primaryimage" may be any
    // picture of the text, so og:site_name and og:image win.
    let json_ld = r#"<script type="application/ld+json">{"@context":"https://schema.org","@graph":[{"@type":"Article","@id":"https://news.example.com/foxes/#article","headline":"Foxes and dogs","author":{"@id":"https://news.example.com/#/schema/person/jane"},"publisher":{"@id":"https://news.example.com/#organization"},"image":{"@id":"https://news.example.com/foxes/#primaryimage"},"datePublished":"2026-11-20T08:00:00+00:00"},{"@type":"ImageObject","@id":"https://news.example.com/foxes/#primaryimage","url":"https://news.example.com/img/lead.jpg"},{"@type":"Organization","@id":"https://news.example.com/#organization","name":"Example News"},{"@type":"Person","@id":"https://news.example.com/#/schema/person/jane","name":"Jane Doe"}]}</script>"#;
    let meta = r#"<meta property="og:site_name" content="OG site"><meta property="og:image" content="https://cdn.example.com/og.jpg">"#;
    let html = page(
        &format!("<title>Page title</title>{json_ld}{meta}"),
        &news_body(),
    );
    let article = Document::parse_with_url(html, "https://news.example.com/foxes/")
        .article()
        .unwrap();

    assert_eq!(article.title.as_deref(), Some("Foxes and dogs"));
    assert_eq!(
        article.published_time.as_deref(),
        Some("2026-11-20T08:00:00+00:00")
    );
    assert_eq!(article.site_name.as_deref(), Some("OG site"));
    assert_eq!(
        article.image.as_deref(),
        Some("https://cdn.example.com/og.jpg")
    );
}

#[test]
fn metadata_from_json_ld_as_sites_write_it() {
    // a raw line break in a string and a trailing semicolon: not JSON, read anyway
    let json_ld = "<script type=\"application/ld+json\">\n{\"@type\":\"NewsArticle\",\"headline\":\"Foxes and dogs\",\"description\":\"What the fox\ndid.\",\"author\":\"Jane Doe\"};\n</script>";
    let html = page(&format!("<title>Page title</title>{json_ld}"), &news_body());
    let article = Document::parse_with_url(html, "https://news.example.com/x")
        .article()
        .unwrap();

    assert_eq!(article.title.as_deref(), Some("Foxes and dogs"));
    assert_eq!(article.excerpt.as_deref(), Some("What the fox did."));
    assert_eq!(article.byline.as_deref(), Some("Jane Doe"));
}

#[test]
fn image_is_the_image_not_its_type_or_size() {
    // og:image:type came after og:image and took its place: "image/jpeg" as the address of the image
    let meta = r#"<meta property="og:image" content="https://cdn.example.com/lead.webp"><meta property="og:image:width" content="1920"><meta property="og:image:type" content="image/jpeg"><meta property="og:title:alt" content="not the title"><meta property="og:title" content="The title">"#;
    let article = Document::parse_with_url(page(meta, &news_body()), "https://news.example.com/x")
        .article()
        .unwrap();

    assert_eq!(
        article.image.as_deref(),
        Some("https://cdn.example.com/lead.webp")
    );
    assert_eq!(article.title.as_deref(), Some("The title"));
}

#[test]
fn image_is_a_web_address_only() {
    for image in [
        "javascript:alert(1)",
        "data:image/svg+xml,<svg onload=alert(1)>",
        "vbscript:x",
    ] {
        let meta = format!(r#"<meta property="og:image" content="{image}">"#);
        let with_url =
            Document::parse_with_url(page(&meta, &news_body()), "https://news.example.com/x")
                .article();
        assert_eq!(with_url.unwrap().image, None, "{image}");
        assert_eq!(
            Document::parse(page(&meta, &news_body()))
                .article()
                .unwrap()
                .image,
            None,
            "{image}"
        );
    }
    let meta = r#"<meta property="og:image" content="/img/a.png">"#;
    assert_eq!(
        Document::parse(page(meta, &news_body()))
            .article()
            .unwrap()
            .image
            .as_deref(),
        Some("/img/a.png")
    );
}

#[test]
fn metadata_from_meta_tags_when_there_is_no_json_ld() {
    let meta = r#"<meta property="og:title" content="The &amp; title"><meta property="og:site_name" content="Example News"><meta name="author" content="Meta Author"><meta property="article:published_time" content="2026-11-21"><meta name="description" content="A description."><meta name="twitter:image" content="/t.jpg"><script type="application/ld+json">{ broken json</script>"#;
    let html = page(&format!("<title>Page title</title>{meta}"), &news_body());
    let article = Document::parse_with_url(html, "https://news.example.com/x")
        .article()
        .unwrap();

    assert_eq!(article.title.as_deref(), Some("The & title"));
    assert_eq!(article.byline.as_deref(), Some("Meta Author"));
    assert_eq!(article.excerpt.as_deref(), Some("A description."));
    assert_eq!(article.site_name.as_deref(), Some("Example News"));
    assert_eq!(article.published_time.as_deref(), Some("2026-11-21"));
    assert_eq!(
        article.image.as_deref(),
        Some("https://news.example.com/t.jpg")
    );
}

#[test]
fn title_without_the_site_name() {
    for (title, expected) in [
        (
            "A long article title about foxes | Example News",
            "A long article title about foxes",
        ),
        (
            "Example News - A long article title about foxes and dogs",
            "A long article title about foxes and dogs",
        ),
        (
            "Example News: A long article title about foxes",
            "A long article title about foxes",
        ),
        ("Short | Site", "Short | Site"),
    ] {
        let html = page(
            &format!("<title>{title}</title>"),
            &format!("<div><p>{PARAGRAPH}</p><p>{PARAGRAPH}</p></div>"),
        );
        assert_eq!(
            Document::parse(html).article().unwrap().title.as_deref(),
            Some(expected),
            "{title}"
        );
    }
}

#[test]
fn a_page_without_text_has_no_article() {
    assert!(Document::parse("").article().is_none());
    assert!(
        Document::parse("<html><body><script>x()</script><img src=a.png></body></html>")
            .article()
            .is_none()
    );
    assert!(html_to_article("", None).is_none());
}

#[test]
fn a_short_page_still_gives_its_text() {
    // less than 500 chars: Readability tries again with fewer rules and takes the longest result
    let html = page(
        "<title>Note</title>",
        r#"<div class="comment"><p>Only a short note here, in a part named comment.</p></div>"#,
    );
    let article = Document::parse(html).article().unwrap();
    assert_eq!(
        article.text_content(),
        "Only a short note here, in a part named comment."
    );
}

#[test]
fn data_tables_are_kept_layout_lists_of_links_are_not() {
    let rows: String = (1..=12)
        .map(|i| {
            format!(
                "<tr><td>Fox {i}</td><td>{} kg</td><td>Forest</td></tr>",
                i * 3
            )
        })
        .collect();
    let body = format!(
        r#"<div class="content"><p>{PARAGRAPH}</p><table><tr><th>Name</th><th>Weight</th><th>Home</th></tr>{rows}</table><p>{PARAGRAPH}</p><ul class="related"><li><a href="/1">Related one</a></li><li><a href="/2">Related two</a></li></ul></div>"#
    );
    let article = Document::parse(page(
        "<title>Foxes by weight in a forest near us</title>",
        &body,
    ))
    .article()
    .unwrap();

    assert!(
        article.content.contains("<th>Weight</th>"),
        "{}",
        article.content
    );
    assert!(
        article.markdown().contains("| Fox 12 | 36 kg | Forest |"),
        "{}",
        article.markdown()
    );
    assert!(
        !article.text_content().contains("Related one"),
        "{}",
        article.content
    );
}

#[test]
fn is_probably_readable_for_an_article_not_for_a_list_of_links() {
    assert!(Document::parse(page("", &news_body())).is_probably_readable());
    assert!(Document::parse(page("", &news_body())).is_probably_readable_with(100, 5.0));

    let links: String = (1..=50)
        .map(|i| format!(r#"<li><a href="/{i}">Story number {i}</a></li>"#))
        .collect();
    assert!(!Document::parse(page("", &format!("<ul>{links}</ul>"))).is_probably_readable());
    let hidden = format!("<p hidden>{PARAGRAPH}{PARAGRAPH}{PARAGRAPH}</p>");
    assert!(!Document::parse(page("", &hidden)).is_probably_readable());
    assert!(!is_probably_readable(""));
}

const FIXTURES: [(&str, &str); 14] = [
    ("quotes/page1.html", "https://quotes.toscrape.com/"),
    ("quotes/page2.html", "https://quotes.toscrape.com/page/2/"),
    (
        "quotes/author-einstein.html",
        "https://quotes.toscrape.com/author/Albert-Einstein/",
    ),
    (
        "quotes/tag-love.html",
        "https://quotes.toscrape.com/tag/love/",
    ),
    (
        "quotes/tableful.html",
        "https://quotes.toscrape.com/tableful/",
    ),
    ("quotes/login.html", "https://quotes.toscrape.com/login"),
    ("books/index.html", "https://books.toscrape.com/"),
    (
        "books/category-mystery.html",
        "https://books.toscrape.com/catalogue/category/books/mystery_3/index.html",
    ),
    (
        "books/product-light-in-the-attic.html",
        "https://books.toscrape.com/catalogue/a-light-in-the-attic_1000/index.html",
    ),
    (
        "webscraper/allinone.html",
        "https://webscraper.io/test-sites/e-commerce/allinone",
    ),
    (
        "webscraper/laptops.html",
        "https://webscraper.io/test-sites/e-commerce/static/computers/laptops",
    ),
    (
        "webscraper/product-31.html",
        "https://webscraper.io/test-sites/e-commerce/static/product/31",
    ),
    (
        "webscraper/tables.html",
        "https://webscraper.io/test-sites/tables",
    ),
    (
        "webscraper/pagination.html",
        "https://webscraper.io/test-sites/pagination",
    ),
];

#[test]
fn the_fixture_pages_give_an_article_or_nothing_and_never_panic() {
    for (path, url) in FIXTURES {
        let html = fs::read_to_string(root().join("testdata").join(path)).unwrap();
        let Some(article) = Document::parse_with_url(html.as_str(), url).article() else {
            continue;
        };
        assert!(article.length() > 0, "{path}");
        let _ = article.markdown();

        // the free function is the method of the parsed page
        let same = html_to_article(&html, Some(url)).unwrap();
        assert_eq!(same.content, article.content, "{path}");
        assert_eq!(same.title, article.title, "{path}");
    }
}

// ----- SanitizerAndReadabilityPackageTests.cs -----

#[test]
fn html_to_article_is_the_article_of_the_parsed_page() {
    let html = "<html><head><title>A title of the story about foxes</title></head><body><nav><a href=/>Home</a></nav>\
        <article><p>The quick brown fox jumps over the lazy dog, again and again, while the reporters watch, take notes, and ask.</p>\
        <p>A second paragraph, long enough to count as one, with <a href=\"/more\">a link</a> in it, as the rules say.</p></article></body></html>";

    let article = html_to_article(html, Some("https://example.com/news/1")).unwrap();
    let expected = Document::parse_with_url(html, "https://example.com/news/1")
        .article()
        .unwrap();
    assert_eq!(article.content, expected.content);
    assert_eq!(article.title, expected.title);
    assert!(article
        .markdown()
        .contains("[a link](https://example.com/more)"));

    assert!(html_to_article("", None).is_none());
    assert!(!is_probably_readable(""));
    assert!(!is_probably_readable(html));
    assert!(Document::parse(html).is_probably_readable_with(50, 5.0));
}

// ----- ArticleAndSanitizerHardeningTests.cs -----

/// Sanitize, Article and IsProbablyReadable on hostile markup: linear time, nothing panics.
#[test]
fn hostile_markup_is_read_in_linear_time() {
    const MANY: usize = 100_000;
    let hostile: [(&str, String); 11] = [
        ("deep divs", "<div>".repeat(MANY) + "text, with commas" + &"</div>".repeat(MANY)),
        ("deep divs with line breaks", "<div>x<br>".repeat(MANY / 4) + &"</div>".repeat(MANY / 4)),
        ("deep headings", "<title>A title of the page here</title>".to_string() + &"<h2>".repeat(MANY) + "x" + &"</h2>".repeat(MANY)),
        ("deep bylines", "<div class=\"author\">".repeat(MANY) + "x" + &"</div>".repeat(MANY)),
        ("deep articles", "<article>".repeat(MANY / 4) + &"text of an article, long enough to count. ".repeat(10) + &"</article>".repeat(MANY / 4)),
        ("deep spans", "<span>".repeat(MANY) + "x"),
        ("unclosed paragraphs", "<p>a".repeat(MANY)),
        ("unclosed list items", "<ul>".to_string() + &"<li>a".repeat(MANY)),
        ("unclosed cells", "<table><tr><td>a".repeat(MANY / 4)),
        ("cells out of tables", "<p><td><div>a".repeat(MANY / 4)),
        ("many paragraphs", "<div>".to_string() + &"<div class=\"x\"><p>Some text, with commas, long enough to count as a paragraph.</p></div>".repeat(MANY / 4) + "</div>"),
    ];
    for (name, body) in hostile {
        let html = format!("<html><body>{body}</body></html>");
        let (done, wait) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let started = Instant::now();
            let doc = Document::parse(html);
            let sanitized = doc.sanitize();
            let _ = doc.article();
            let _ = doc.is_probably_readable();
            let _ = done.send((sanitized, started.elapsed()));
        });
        // Milliseconds when linear, well under the limit on a slow CI runner; the test does not wait for a quadratic run.
        let (sanitized, took) = wait
            .recv_timeout(Duration::from_secs(10))
            .unwrap_or_else(|_| panic!("not done in 10 s: {name}"));
        eprintln!("{name}: {took:?}");
        assert_eq!(sanitized, sanitize_html(&sanitized), "{name}");
    }
}

#[test]
fn text_length_is_counted_as_dotnet() {
    // a char outside the BMP is two UTF-16 code units, as .NET and JavaScript count
    let html = page(
        "<title>Emoji</title>",
        &format!("<div><p>{PARAGRAPH} 😀</p></div>"),
    );
    let article = Document::parse(html).article().unwrap();
    assert_eq!(
        article.length(),
        html_to_text(&article.content).chars().count() + 1
    );
}
