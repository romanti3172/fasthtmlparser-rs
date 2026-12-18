//! `json_ld()`: compared with what z3l.FastHtmlParser (.NET) makes of the conformance pages (the `jsonLd` field of
//! tools/conformance/Features.cs), and the tests of the .NET version (JsonLdTests.cs) ported.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::json::{read_values, JsonValue};
use crate::jsonld::parse_number;
use crate::{Decimal, Document, StructuredData, StructuredDataSource, StructuredItem};

// ----- conformance -----

const PAGE_URL: &str = "https://Example.com:443/catalog/page-1.html?sort=asc#top";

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

fn s(v: &str) -> JsonValue {
    JsonValue::String(v.to_string())
}

fn opt(v: Option<impl AsRef<str>>) -> JsonValue {
    v.map_or(JsonValue::Null, |v| s(v.as_ref()))
}

fn strings<T: AsRef<str>>(v: impl IntoIterator<Item = T>) -> JsonValue {
    JsonValue::Array(v.into_iter().map(|x| s(x.as_ref())).collect())
}

fn obj(props: Vec<(&str, JsonValue)>) -> JsonValue {
    JsonValue::Object(props.into_iter().map(|(n, v)| (n.to_string(), v)).collect())
}

fn short(item: &StructuredItem<'_>) -> JsonValue {
    obj(vec![
        ("types", strings(item.types())),
        ("id", opt(item.id())),
        ("value", item.value().clone()),
    ])
}

/// What Features.cs writes for `jsonLd`; findAll and findById for the keys the .NET dump has.
fn dump(data: &StructuredData, want: &JsonValue) -> JsonValue {
    let mut items = Vec::new();
    for item in data.items() {
        let mut getters: Vec<(String, JsonValue)> = Vec::new();
        for (name, _) in item.value().as_object().unwrap() {
            if getters.iter().any(|(n, _)| n == name) {
                continue; // a repeated property: the getters read the last one
            }
            getters.push((
                name.clone(),
                obj(vec![
                    ("string", opt(item.get_string(name))),
                    ("strings", strings(item.get_strings(name))),
                    (
                        "decimal",
                        opt(item.get_decimal(name).map(|d| d.to_string())),
                    ),
                    ("url", opt(item.get_url(name))),
                    ("urls", strings(item.get_urls(name))),
                    (
                        "items",
                        JsonValue::Array(item.get_items(name).iter().map(short).collect()),
                    ),
                ]),
            ));
        }
        items.push(obj(vec![
            ("types", strings(item.types())),
            ("id", opt(item.id())),
            ("position", JsonValue::Number(item.position().to_string())),
            ("value", item.value().clone()),
            ("getters", JsonValue::Object(getters)),
        ]));
    }
    let errors = data
        .errors()
        .iter()
        .map(|e| JsonValue::Number(e.position.to_string()))
        .collect();
    let keys = |field: &str| -> Vec<String> {
        want.get(field)
            .and_then(|v| v.as_object())
            .map_or(Vec::new(), |o| o.iter().map(|(k, _)| k.clone()).collect())
    };
    let find_all = keys("findAll")
        .into_iter()
        .map(|t| {
            let found = JsonValue::Array(data.find_all(&t).iter().map(short).collect());
            (t, found)
        })
        .collect();
    let find_by_id = keys("findById")
        .into_iter()
        .map(|id| {
            let found = data.find_by_id(&id).map_or(JsonValue::Null, |i| short(&i));
            (id, found)
        })
        .collect();
    obj(vec![
        ("items", JsonValue::Array(items)),
        ("errors", JsonValue::Array(errors)),
        ("findAll", JsonValue::Object(find_all)),
        ("findById", JsonValue::Object(find_by_id)),
    ])
}

/// The ids and types Features.cs collects (to check that the dump has a key for each of them).
fn collect(v: &JsonValue, types: &mut Vec<String>, ids: &mut Vec<String>, depth: usize) {
    if depth > 64 {
        return;
    }
    match v {
        JsonValue::Array(a) => a.iter().for_each(|x| collect(x, types, ids, depth + 1)),
        JsonValue::Object(o) => {
            for (name, value) in o {
                if name == "@type" {
                    match value {
                        JsonValue::String(t) => types.push(t.clone()),
                        JsonValue::Array(a) => {
                            types.extend(a.iter().filter_map(|t| t.as_str().map(str::to_string)))
                        }
                        _ => {}
                    }
                } else if name == "@id" && value.as_str().is_some() {
                    ids.push(value.as_str().unwrap().to_string());
                } else {
                    collect(value, types, ids, depth + 1);
                }
            }
        }
        _ => {}
    }
}

/// Where two values first differ: ["items", "0", "getters", "name", "url"].
fn first_difference(g: &JsonValue, w: &JsonValue, mut at: Vec<String>) -> Vec<String> {
    match (g, w) {
        (JsonValue::Array(a), JsonValue::Array(b)) if a.len() == b.len() => {
            if let Some(i) = (0..a.len()).find(|&i| a[i] != b[i]) {
                at.push(i.to_string());
                return first_difference(&a[i], &b[i], at);
            }
            at
        }
        (JsonValue::Object(a), JsonValue::Object(b)) if a.len() == b.len() => {
            for ((n, x), (m, y)) in a.iter().zip(b) {
                if n != m {
                    return at;
                }
                if x != y {
                    at.push(n.clone());
                    return first_difference(x, y, at);
                }
            }
            at
        }
        _ => at,
    }
}

fn pointer<'v>(mut v: &'v JsonValue, at: &[String]) -> Option<&'v JsonValue> {
    for step in at {
        v = match v {
            JsonValue::Array(a) => a.get(step.parse::<usize>().ok()?)?,
            JsonValue::Object(o) => &o.iter().find(|(n, _)| n == step)?.1,
            _ => return None,
        };
    }
    Some(v)
}

fn clip(v: Option<&JsonValue>) -> String {
    let Some(v) = v else {
        return "(none)".to_string();
    };
    let s = v.to_string();
    if s.len() > 1500 {
        let mut end = 1500;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}...", &s[..end])
    } else {
        s
    }
}

fn parse_file(path: &Path) -> JsonValue {
    let mut values = Vec::new();
    read_values(&fs::read(path).unwrap(), &mut values).unwrap();
    values.pop().unwrap()
}

fn compare_set(input: &Path, expected: &Path, failed: &mut Vec<String>) -> (usize, usize, usize) {
    let (mut pages, mut items, mut errors) = (0, 0, 0);
    let files = json_files(expected);
    assert!(
        !files.is_empty(),
        "no expected data in {}",
        expected.display()
    );
    for file in files {
        let name = file.file_stem().unwrap().to_string_lossy().into_owned();
        let source = fs::read(input.join(format!("{name}.html"))).unwrap();
        let all = parse_file(&file);
        let want = all.get("jsonLd").expect("a jsonLd field");
        let doc = Document::parse_with_url(String::from_utf8(source).unwrap(), PAGE_URL);
        let data = doc.json_ld();
        let got = dump(&data, want);
        pages += 1;
        items += data.len();
        errors += data.errors().len();

        let (mut types, mut ids) = (Vec::new(), Vec::new());
        for item in data.items() {
            collect(item.value(), &mut types, &mut ids, 0);
        }
        for t in types {
            if want.get("findAll").and_then(|f| f.get(&t)).is_none() {
                failed.push(format!("{name} findAll: no key {t:?} in the .NET dump"));
            }
        }
        for id in ids {
            if want.get("findById").and_then(|f| f.get(&id)).is_none() {
                failed.push(format!("{name} findById: no key {id:?} in the .NET dump"));
            }
        }
        for field in ["items", "errors", "findAll", "findById"] {
            let (g, w) = (got.get(field).unwrap(), want.get(field).unwrap());
            if g != w {
                let at = first_difference(g, w, vec![field.to_string()]);
                let (g, w) = (pointer(g, &at[1..]), pointer(w, &at[1..]));
                failed.push(format!(
                    "{name} {}:\n  got  {}\n  want {}",
                    at.join(" / "),
                    clip(g),
                    clip(w)
                ));
            }
        }
    }
    (pages, items, errors)
}

#[test]
fn json_ld_as_dotnet() {
    let mut failed = Vec::new();
    let (mut pages, mut items, mut errors) = (0, 0, 0);
    let mut sets: Vec<(PathBuf, PathBuf)> = SETS
        .iter()
        .map(|(i, e)| (root().join(i), root().join(e)))
        .collect();
    // an extra set made with the .NET tool (fuzzing): FHP_JSONLD_EXTRA=<input dir>;<expected dir>
    if let Ok(extra) = std::env::var("FHP_JSONLD_EXTRA") {
        let (i, e) = extra.split_once(';').unwrap();
        sets.push((PathBuf::from(i), PathBuf::from(e)));
    }
    for (input, expected) in sets {
        let (p, i, e) = compare_set(&input, &expected, &mut failed);
        pages += p;
        items += i;
        errors += e;
    }
    eprintln!(
        "json_ld: {pages} pages, {items} items, {errors} errors, {} mismatches",
        failed.len()
    );
    assert!(
        failed.is_empty(),
        "{} mismatches:\n{}",
        failed.len(),
        failed[..failed.len().min(20)].join("\n")
    );
}

// ----- the tests of the .NET version -----

fn read(html: &str) -> StructuredData {
    Document::parse(html).json_ld()
}

fn read_url(html: &str, url: &str) -> StructuredData {
    Document::parse_with_url(html, url).json_ld()
}

fn page(blocks: &[&str]) -> String {
    let mut s = String::from("<html><head>");
    for b in blocks {
        s.push_str("<script type=\"application/ld+json\">");
        s.push_str(b);
        s.push_str("</script>");
    }
    s.push_str("</head><body></body></html>");
    s
}

fn dec(s: &str) -> Decimal {
    Decimal::parse_invariant(s).unwrap()
}

fn first_types(data: &StructuredData) -> Vec<String> {
    data.items()
        .iter()
        .map(|i| i.types()[0].to_string())
        .collect()
}

#[test]
fn product_with_an_offer() {
    let data = read(&page(&[
        r#"{"@context":"https://schema.org","@type":"Product","name":"X","offers":{"@type":"Offer","price":"21699","priceCurrency":"RUB"}}"#,
    ]));
    assert_eq!(data.len(), 1);
    assert!(data.errors().is_empty());
    let product = data.items()[0];
    assert_eq!(product.source(), StructuredDataSource::JsonLd);
    assert_eq!(product.types(), ["Product"]);
    assert!(product.is("Product"));
    assert!(product.is("product"));
    assert!(product.is("https://schema.org/Product"));
    assert!(!product.is("Offer"));
    assert_eq!(product.get_string("name").as_deref(), Some("X"));

    let offer = product.get_item("offers").unwrap();
    assert!(offer.is("Offer"));
    assert_eq!(offer.get_decimal("price"), Some(dec("21699")));
    assert_eq!(offer.get_string("price").as_deref(), Some("21699"));
    assert_eq!(offer.get_string("priceCurrency").as_deref(), Some("RUB"));
    assert_eq!(data.find("Product"), Some(product));
    assert_eq!(
        data.find("Offer").unwrap().get_decimal("price"),
        Some(dec("21699"))
    );
}

#[test]
fn graph_is_opened_m_video() {
    let data = read(&page(&[r#"
        {"@context":"https://schema.org/","@graph":[{"@type":"BreadcrumbList","itemListElement":[{"@type":"ListItem","position":1,"name":"Главная","item":"https://www.mvideo.ru/"}]},
        {"@type":"Product","name":"Смартфон Apple iPhone 16 128GB Black (без RuStore)","sku":"30074323","brand":{"@type":"Brand","name":"Apple"},
        "offers":{"@type":"Offer","url":"https://www.mvideo.ru/products/30074323","price":69999,"priceCurrency":"RUB","availability":"https://schema.org/InStock"}}]}
        "#]));
    assert_eq!(first_types(&data), ["BreadcrumbList", "Product"]);
    let product = data.find("Product").unwrap();
    assert_eq!(
        product
            .get_item("brand")
            .unwrap()
            .get_string("name")
            .as_deref(),
        Some("Apple")
    );
    assert_eq!(product.get_string("sku").as_deref(), Some("30074323"));
    let offer = product.get_item("offers").unwrap();
    assert_eq!(offer.get_decimal("price"), Some(dec("69999")));
    assert_eq!(offer.get_string("price").as_deref(), Some("69999"));
    assert_eq!(
        offer.get_string("availability").as_deref(),
        Some("https://schema.org/InStock")
    );
    assert_eq!(
        data.find("ListItem").unwrap().get_string("name").as_deref(),
        Some("Главная")
    );
}

#[test]
fn array_at_the_top_and_variants_nike() {
    let data = read(&page(&[r#"
        [{"@context":"https://schema.org","@type":"ProductGroup","@id":"https://www.nike.com/t/air-force-1#group","name":"Air Force 1 Low Men's Shoes","productGroupID":"XVPIszaq",
        "hasVariant":[{"@type":"Product","name":"Size 6","size":"6","offers":{"@type":"Offer","price":73.97,"priceCurrency":"USD"}},
        {"@type":"Product","name":"Size 6.5","size":"6.5","offers":{"@type":"Offer","price":"73.97","priceCurrency":"USD","availability":"https://schema.org/OutOfStock"}}]}]
        "#]));
    assert_eq!(data.len(), 1);
    let group = data.items()[0];
    assert_eq!(group.id(), Some("https://www.nike.com/t/air-force-1#group"));
    assert!(!group.is("Product"));

    let variants = data.find_all("Product");
    assert_eq!(variants.len(), 2);
    let sizes: Vec<_> = variants
        .iter()
        .map(|v| v.get_string("size").unwrap())
        .collect();
    assert_eq!(sizes, ["6", "6.5"]);
    assert_eq!(
        variants[0].get_item("offers").unwrap().get_decimal("price"),
        Some(dec("73.97"))
    );
    assert_eq!(
        variants[1].get_item("offers").unwrap().get_decimal("price"),
        Some(dec("73.97"))
    );
    assert_eq!(group.get_items("hasVariant").len(), 2);
    assert_eq!(
        data.find_by_id("https://www.nike.com/t/air-force-1#group"),
        Some(group)
    );
}

#[test]
fn trailing_comma_after_the_block_kaspi() {
    let data = read(
        r#"<script type="application/ld+json">
{"@context":"https://schema.org","@type":"BreadcrumbList","itemListElement":[
{"@type":"ListItem","position":1,"item":{"@id":"https://kaspi.kz/shop/","name":"Kaspi Магазин"}},
{"@type":"ListItem","position":2,"item":{"@id":"https://kaspi.kz/shop/c/smartphones%20and%20gadgets","name":"Телефоны и гаджеты"}},
{"@type":"ListItem","position":3,"item":{"@id":"https://kaspi.kz/shop/c/smartphones","name":"Смартфоны"}}]},
</script>"#,
    );
    assert!(data.errors().is_empty());
    let crumbs = data
        .find("BreadcrumbList")
        .unwrap()
        .get_items("itemListElement");
    // "item" has a name of its own: a crumb, not a reference to follow
    let names: Vec<_> = crumbs
        .iter()
        .map(|c| c.get_item("item").unwrap().get_string("name").unwrap())
        .collect();
    assert_eq!(names, ["Kaspi Магазин", "Телефоны и гаджеты", "Смартфоны"]);
    let positions: Vec<_> = crumbs
        .iter()
        .map(|c| c.get_string("position").unwrap())
        .collect();
    assert_eq!(positions, ["1", "2", "3"]);
    assert_eq!(
        crumbs[2].get_url("item").as_deref(),
        Some("https://kaspi.kz/shop/c/smartphones")
    );
}

#[test]
fn relative_addresses_are_made_absolute() {
    let block = r#"
        {"@context":"https://schema.org","@type":"BreadcrumbList","itemListElement":[
        {"@type":"ListItem","position":1,"name":"Главная","item":"/"},
        {"@type":"ListItem","position":2,"name":"Электроника","item":"/c/el"},
        {"@type":"ListItem","position":3,"item":{"@id":"/c/phones","name":"Смартфоны"}}]}
        "#;
    let data = read_url(&page(&[block]), "https://shop.example.com/p/iphone-16");
    let crumbs = data
        .find("BreadcrumbList")
        .unwrap()
        .get_items("itemListElement");
    let urls: Vec<_> = crumbs.iter().map(|c| c.get_url("item").unwrap()).collect();
    assert_eq!(
        urls,
        [
            "https://shop.example.com/",
            "https://shop.example.com/c/el",
            "https://shop.example.com/c/phones"
        ]
    );

    // without the address of the page they stay as written
    let data = read(&page(&[block]));
    let crumbs = data
        .find("BreadcrumbList")
        .unwrap()
        .get_items("itemListElement");
    assert_eq!(crumbs[1].get_url("item").as_deref(), Some("/c/el"));
}

#[test]
fn images_as_strings_arrays_and_objects() {
    let data = read_url(
        &page(&[r#"
        {"@type":"Product","name":"x",
         "image":["/i/1.jpg",{"@type":"ImageObject","url":"https://cdn.example.com/2.jpg"},{"@type":"ImageObject","contentUrl":"3.jpg"}],
         "logo":{"@type":"ImageObject","url":"/logo.png"}}
        "#]),
        "https://example.com/p/1",
    );
    let product = data.items()[0];
    assert_eq!(
        product.get_url("image").as_deref(),
        Some("https://example.com/i/1.jpg")
    );
    assert_eq!(
        product.get_urls("image"),
        [
            "https://example.com/i/1.jpg",
            "https://cdn.example.com/2.jpg",
            "https://example.com/p/3.jpg"
        ]
    );
    assert_eq!(
        product.get_url("logo").as_deref(),
        Some("https://example.com/logo.png")
    );
    assert_eq!(product.get_url("video"), None);
    assert!(product.get_urls("video").is_empty());
}

#[test]
fn html_entities_in_strings_are_decoded() {
    let data = read(&page(&[
        r#"{"@type":"Product","name":"Сметана 15%, 250&nbsp;г","brand":"Tom &amp; Jerry","description":"AT&T  "}"#,
    ]));
    let product = data.items()[0];
    assert_eq!(
        product.get_string("name").as_deref(),
        Some("Сметана 15%, 250\u{a0}г")
    );
    assert_eq!(product.get_string("brand").as_deref(), Some("Tom & Jerry"));
    assert_eq!(product.get_string("description").as_deref(), Some("AT&T"));
    // the value itself is as the page wrote it
    assert_eq!(
        product.value().get("brand").unwrap().as_str(),
        Some("Tom &amp; Jerry")
    );
}

#[test]
fn references_by_id_are_followed_yoast() {
    let data = read(&page(&[r#"
        {"@context":"https://schema.org","@graph":[
         {"@type":"WebPage","@id":"https://example.com/p/#webpage","name":"Page","breadcrumb":{"@id":"https://example.com/p/#breadcrumb"},"isPartOf":{"@id":"https://example.com/#website"}},
         {"@type":"BreadcrumbList","@id":"https://example.com/p/#breadcrumb","itemListElement":[{"@type":"ListItem","position":1,"name":"Home"}]},
         {"@type":"WebSite","@id":"https://example.com/#website","name":"Example","publisher":{"@id":"https://example.com/#org"}},
         {"@type":"Organization","@id":"https://example.com/#org","name":"Example Inc.","logo":{"@type":"ImageObject","@id":"https://example.com/#logo","url":"https://example.com/logo.png"}}]}
        "#]));
    let web_page = data.find("WebPage").unwrap();
    assert_eq!(data.find("BreadcrumbList"), web_page.get_item("breadcrumb"));
    let publisher = web_page
        .get_item("isPartOf")
        .unwrap()
        .get_item("publisher")
        .unwrap();
    assert_eq!(
        publisher.get_string("name").as_deref(),
        Some("Example Inc.")
    );
    // an id that is nowhere on the page: the reference itself
    let other = read(&page(&[
        r##"{"@type":"WebPage","breadcrumb":{"@id":"#none"}}"##,
    ]));
    let missing = other.items()[0].get_item("breadcrumb").unwrap();
    assert_eq!(missing.id(), Some("#none"));
    assert!(missing.types().is_empty());
    // nested items are found by id too; references are not items
    assert_eq!(
        data.find_by_id("https://example.com/#logo")
            .unwrap()
            .get_url("url")
            .as_deref(),
        Some("https://example.com/logo.png")
    );
    assert!(data
        .find_by_id("https://example.com/p/#breadcrumb")
        .unwrap()
        .is("BreadcrumbList"));
    assert_eq!(data.find_by_id("#none"), None);
}

#[test]
fn get_url_of_a_reference_is_the_address_of_the_item() {
    let data = read(&page(&[r#"
        {"@context":"https://schema.org","@graph":[
         {"@type":"Article","@id":"https://example.com/p/#article","image":{"@id":"https://example.com/p/#primaryimage"},"thumbnailUrl":"https://example.com/t.jpg"},
         {"@type":"ImageObject","@id":"https://example.com/p/#primaryimage","url":"https://example.com/photo.jpg","contentUrl":"https://example.com/photo.jpg"}]}
        "#]));
    let article = data.find("Article").unwrap();
    assert_eq!(
        article.get_url("image").as_deref(),
        Some("https://example.com/photo.jpg")
    );
    assert_eq!(article.get_urls("image"), ["https://example.com/photo.jpg"]);
    // an id that is nowhere on the page: the id itself, as before
    let other = read(&page(&[
        r##"{"@type":"Article","image":{"@id":"https://example.com/#none"}}"##,
    ]));
    assert_eq!(
        other.items()[0].get_url("image").as_deref(),
        Some("https://example.com/#none")
    );
}

#[test]
fn blocks_of_the_page_in_order_with_positions() {
    let first =
        r#"<script type="application/ld+json">{"@type":"Organization","name":"A"}</script>"#;
    let second = r#"<script type="application/ld+json">[{"@type":"WebSite"},{"@type":"Product","name":"B"}]</script>"#;
    let html = format!(
        "<html><head><title>t</title>{first}<script>var x = {{\"@type\":\"Product\"}};</script>\
         <script type=\"application/json\">{{\"@type\":\"Product\"}}</script></head><body><p>text</p>{second}</body></html>"
    );
    let data = read(&html);
    assert_eq!(first_types(&data), ["Organization", "WebSite", "Product"]);
    let items = data.items();
    assert_eq!(items[0].position(), html.find(first).unwrap());
    assert_eq!(items[1].position(), html.find(second).unwrap());
    assert_eq!(items[1].position(), items[2].position());
}

#[test]
fn type_attribute_variants() {
    for t in [
        "application/ld+json",
        "APPLICATION/LD+JSON",
        " application/ld+json ",
        "application/ld+json; charset=utf-8",
    ] {
        let data = read(&format!(
            "<script type=\"{t}\">{{\"@type\":\"Thing\"}}</script>"
        ));
        assert_eq!(data.len(), 1, "{t}");
    }
    for t in [
        "application/json",
        "text/javascript",
        "application/ld+json2",
        "",
    ] {
        assert_eq!(
            read(&format!(
                "<script type=\"{t}\">{{\"@type\":\"Thing\"}}</script>"
            ))
            .len(),
            0,
            "{t}"
        );
    }
    assert_eq!(read("<script>{\"@type\":\"Thing\"}</script>").len(), 0);
}

#[test]
fn types() {
    let data = read(&page(&[
        r#"{"@type":["http://schema.org/Product","schema:Thing","https://example.com/vocab/Widget",""," "]}"#,
    ]));
    let item = data.items()[0];
    assert_eq!(
        item.types(),
        ["Product", "Thing", "https://example.com/vocab/Widget"]
    );
    assert!(item.is("thing"));
    assert_eq!(
        item.to_string(),
        "Product, Thing, https://example.com/vocab/Widget"
    );

    let data = read(&page(&[r#"{"name":"no type"}"#]));
    let untyped = data.items()[0];
    assert!(untyped.types().is_empty());
    assert_eq!(untyped.get_string("name").as_deref(), Some("no type"));

    // find_all compares the whole type
    let data = read(&page(&[
        r#"{"@type":"NewsArticle","author":{"@type":"Person","name":"A"}}"#,
    ]));
    assert_eq!(data.find("Article"), None);
    assert_eq!(
        data.find("person").unwrap().get_string("name").as_deref(),
        Some("A")
    );
}

#[test]
fn context_only_is_no_item() {
    let data = read(&page(&[
        r#"{"@context":"https://schema.org"}"#,
        r#"{"@context":"https://schema.org","@graph":[]}"#,
        "[]",
        "{}",
        "42",
        "\"text\"",
    ]));
    assert_eq!(data.len(), 0);
    assert!(data.errors().is_empty());
    let data = read("<script type=\"application/ld+json\"></script><script type=\"application/ld+json\">  </script>");
    assert_eq!(data.len(), 0);
}

#[test]
fn graph_root_with_a_type_of_its_own_is_an_item_too() {
    let data = read(&page(&[
        r#"{"@type":"WebPage","name":"page","@graph":[{"@type":"Product","name":"p"}]}"#,
    ]));
    assert_eq!(first_types(&data), ["WebPage", "Product"]);
    assert_eq!(
        data.find_all("Product").len(),
        1,
        "the graph is not walked twice"
    );
}

// ----- mistakes put right -----

#[test]
fn raw_line_breaks_and_tabs_in_strings() {
    let data = read(&page(&["{\"@type\":\"Product\",\"name\":\"Line one\nline two\",\"description\":\"a\tb\r\nc\u{1}\"}"]));
    assert!(data.errors().is_empty());
    assert_eq!(
        data.items()[0].get_string("name").as_deref(),
        Some("Line one\nline two")
    );
    assert_eq!(
        data.items()[0].get_string("description").as_deref(),
        Some("a\tb\r\nc\u{1}")
    );
}

#[test]
fn bad_escapes_in_strings() {
    let data = read(&page(&[
        r#"{"@type":"Product","name":"Men\'s shoes","sku":"A\B\x","ok":"A\"\\\/","half":"\u12"}"#,
    ]));
    let item = data.items()[0];
    assert_eq!(item.get_string("name").as_deref(), Some("Men's shoes"));
    assert_eq!(item.get_string("sku").as_deref(), Some(r"A\B\x"));
    assert_eq!(item.get_string("ok").as_deref(), Some("A\"\\/"));
    assert_eq!(item.get_string("half").as_deref(), Some(r"\u12"));
}

#[test]
fn wrappers_comments_and_trailing_commas() {
    for block in [
        r#"<![CDATA[{"@type":"Thing","name":"a"}]]>"#,
        "//<![CDATA[\n{\"@type\":\"Thing\",\"name\":\"a\"}\n//]]>",
        r#"<!--{"@type":"Thing","name":"a"}-->"#,
        r#"{"@type":"Thing","name":"a"};"#,
        r#" {"@type":"Thing","name":"a",} ; "#,
        "/* made by a plugin */ {\"@type\":\"Thing\", // a comment\n  \"name\":\"a\"}",
        r#"[{"@type":"Thing","name":"a"},]"#,
    ] {
        let data = read(&page(&[block]));
        assert!(data.errors().is_empty(), "{block}");
        assert_eq!(data.len(), 1, "{block}");
        assert_eq!(
            data.items()[0].get_string("name").as_deref(),
            Some("a"),
            "{block}"
        );
    }
}

#[test]
fn several_objects_in_one_block() {
    for block in [
        r#"{"@type":"Organization"}{"@type":"Product"}"#,
        r#"{"@type":"Organization"} {"@type":"Product"}"#,
        r#"{"@type":"Organization"},{"@type":"Product"}"#,
        "{\"@type\":\"Organization\",\"name\":\"a\nb\"},\n{\"@type\":\"Product\"}",
    ] {
        let data = read(&page(&[block]));
        assert!(data.errors().is_empty(), "{block}");
        assert_eq!(first_types(&data), ["Organization", "Product"], "{block}");
    }
}

#[test]
fn block_escaped_as_html() {
    let data = read(&page(&[
        "{&quot;@type&quot;:&quot;Product&quot;,&quot;name&quot;:&quot;Tom &amp;amp; Jerry&quot;}",
        "{&#34;@type&#34;:&#34;Thing&#34;}",
    ]));
    assert!(data.errors().is_empty());
    assert_eq!(
        data.find("Product").unwrap().get_string("name").as_deref(),
        Some("Tom & Jerry")
    );
    assert!(data.find("Thing").is_some());

    // mangled beyond that (seen on a page of the Telegraph): an error
    assert_eq!(
        read(&page(&["{ & #34;@type&# 34;: & #34;Thing&# 34;}"]))
            .errors()
            .len(),
        1
    );
}

#[test]
fn broken_block_is_an_error_and_the_others_are_read() {
    let html = page(&[
        r#"{"@type":"Organization","name":"A"}"#,
        r#"{"@type":"Product","name":"B" "price":1}"#,
        "undefined",
        r#"{"@type":"Thing"}"#,
    ]);
    let data = read(&html);
    assert_eq!(first_types(&data), ["Organization", "Thing"]);
    assert_eq!(data.errors().len(), 2);
    assert!(data
        .errors()
        .iter()
        .all(|e| e.source == StructuredDataSource::JsonLd && !e.message.is_empty()));
    let scripts: Vec<usize> = html.match_indices("<script").map(|(i, _)| i).collect();
    let positions: Vec<usize> = data.errors().iter().map(|e| e.position).collect();
    assert_eq!(positions, [scripts[1], scripts[2]]);
    assert!(data.errors()[0].to_string().starts_with("JsonLd at "));

    // what was read before the mistake is kept
    let data = read(&page(&[
        r#"{"@type":"Organization"}{"@type":"Product" "name":"x"}"#,
    ]));
    assert_eq!(first_types(&data), ["Organization"]);
    assert_eq!(data.errors().len(), 1);
}

#[test]
fn hostile_blocks_do_not_panic_or_hang() {
    let started = Instant::now();
    let blocks = [
        "[".repeat(100_000),
        "{\"a\":".repeat(70) + "1" + &"}".repeat(70),
        "{\"a\":\"".to_string() + &"\\".repeat(99_999) + "\"}",
        "\"".to_string() + &"x".repeat(1_000_000),
        "{".repeat(50_000) + &"}".repeat(50_000),
        "[".repeat(7) + "{\"@type\":\"Deep\"}" + &"]".repeat(7),
    ];
    let refs: Vec<&str> = blocks.iter().map(String::as_str).collect();
    let data = read(&page(&refs));
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(first_types(&data), ["Deep"]);
    assert_eq!(data.errors().len(), 5);

    // deep but legal: found within the limits, not walked past them
    let deep = read(&page(&[&("{\"a\":".repeat(60)
        + "{\"@type\":\"Thing\"}"
        + &"}".repeat(60))]));
    assert!(deep.errors().is_empty());
    assert_eq!(deep.find_all("Thing").len(), 1);
}

// ----- values -----

#[test]
fn strings_from_any_value() {
    let data = read(&page(&[r#"
        {"@type":"Thing","s":"  a  ","n":1.50,"t":true,"f":false,"z":null,"e":"","w":"   ","arr":["", "first", "second"],
         "nums":[1, "2", null, {"@value":"3"}, {"x":1}, [4]],"v":{"@value":"value","@language":"ru"},"o":{"name":"x"}}
        "#]));
    let item = data.items()[0];
    assert_eq!(item.get_string("s").as_deref(), Some("a"));
    assert_eq!(item.get_string("n").as_deref(), Some("1.50"));
    assert_eq!(item.get_string("t").as_deref(), Some("true"));
    assert_eq!(item.get_string("f").as_deref(), Some("false"));
    assert_eq!(item.get_string("z"), None);
    assert_eq!(item.get_string("e"), None);
    assert_eq!(item.get_string("w"), None);
    assert_eq!(item.get_string("arr").as_deref(), Some("first"));
    assert_eq!(item.get_strings("arr"), ["first", "second"]);
    assert_eq!(item.get_strings("nums"), ["1", "2", "3", "4"]);
    assert_eq!(item.get_strings("s"), ["a"]);
    assert!(item.get_strings("missing").is_empty());
    assert_eq!(item.get_string("v").as_deref(), Some("value"));
    assert_eq!(item.get_string("o"), None);
    assert_eq!(item.get_string("missing"), None);
    assert!(item.has("z"));
    assert!(!item.has("missing"));
    assert!(item.get_items("s").is_empty());
    assert_eq!(item.get_items("o").len(), 1);
    assert_eq!(item.get_items("nums").len(), 2);
    assert_eq!(item.get_item("missing"), None);
}

#[test]
fn numbers() {
    let data = read(&page(&[r#"
        {"@type":"Offer","a":2599000,"b":"86.99","c":"1 990","d":"1 990,50","e":"1,990.50","f":"1.990,50","g":"1,990","h":"12,5",
         "i":"1,000,000","j":"1.000.000","k":"-5","l":"$86.99","m":"","n":"abc","o":["", "7"],"p":{"@value":"8.5"},"q":true,"r":"1'990","s":"+3","t":1e3,"u":"0.0"}
        "#]));
    let item = data.items()[0];
    let d = |p: &str| item.get_decimal(p).map(|d| d.to_string());
    for (p, want) in [
        ("a", "2599000"),
        ("b", "86.99"),
        ("c", "1990"),
        ("d", "1990.50"),
        ("e", "1990.50"),
        ("f", "1990.50"),
        ("g", "1990"),
        ("h", "12.5"),
        ("i", "1000000"),
        ("j", "1000000"),
        ("k", "-5"),
        ("o", "7"),
        ("p", "8.5"),
        ("r", "1990"),
        ("s", "3"),
        ("t", "1000"),
        ("u", "0.0"),
    ] {
        assert_eq!(d(p).as_deref(), Some(want), "{p}");
    }
    for p in ["l", "m", "n", "q", "missing"] {
        assert_eq!(d(p), None, "{p}");
    }
    assert_eq!(item.get_decimal("d"), Some(dec("1990.5")));
    assert_eq!(item.get_decimal("u"), Some(Decimal::from(0)));
}

// ----- the document -----

#[test]
fn no_data() {
    let data = StructuredData::empty();
    assert_eq!(data.len(), 0);
    assert!(data.errors().is_empty());
    assert_eq!(data.find("Product"), None);
    assert_eq!(data.find_by_id("x"), None);
    assert_eq!(read("").len(), 0);
    assert_eq!(read("<p>no data</p>").len(), 0);
}

#[test]
fn items_outlive_the_document() {
    let data = {
        let doc = Document::parse(page(&[r#"{"@type":"Product","name":"kept"}"#]));
        doc.json_ld()
    };
    assert_eq!(data.items()[0].get_string("name").as_deref(), Some("kept"));
    assert!(data.items()[0].value().as_object().is_some());
}

#[test]
fn non_ascii_and_surrogates() {
    // a lone surrogate cannot be in a Rust string; an escaped one becomes U+FFFD
    let data = read(&page(&[
        "{\"@type\":\"Thing\",\"name\":\"Ёлка 🎄 \\ud83c\\udf84\",\"bad\":\"\\ud800x\"}",
    ]));
    let item = data.items()[0];
    assert_eq!(item.get_string("name").as_deref(), Some("Ёлка 🎄 🎄"));
    assert_eq!(item.get_string("bad").as_deref(), Some("\u{FFFD}x"));
}

#[test]
fn send_and_sync() {
    fn check<T: Send + Sync>() {}
    check::<StructuredData>();
    check::<StructuredItem<'static>>();
}

// ----- the JSON reader and the numbers, against what .NET gives -----

/// Each case: the text, whether System.Text.Json reads it, and the values it reads (before the mistake).
#[test]
fn json_reader_as_system_text_json() {
    let cases: &[(&str, bool, &str)] = &[
        ("", true, ""),
        ("   ", true, ""),
        ("/* c */", true, ""),
        ("// c", true, ""),
        ("1 2", true, "1 2"),
        ("12", true, "12"),
        ("1{", false, ""),
        ("\"a\"\"b\"", true, "\"a\" \"b\""),
        ("truefalse", true, "true false"),
        ("true\"x\"", true, "true \"x\""),
        ("{}1", true, "{} 1"),
        ("{}{}", true, "{} {}"),
        ("[]x", false, "[]"),
        ("1/*c*/2", true, "1 2"),
        ("1//c\n2", true, "1 2"),
        ("1//c\r2", true, "1 2"),
        ("[1//c\r2]", false, ""),
        ("[1//c\u{2028},2]", false, ""),
        ("[1/*c\u{2028}*/]", true, "[1]"),
        ("/* unterminated", false, ""),
        ("/", false, ""),
        ("{\"a\":1,}", true, "{\"a\":1}"),
        ("[1,]", true, "[1]"),
        ("[,]", false, ""),
        ("{,}", false, ""),
        ("[1,,2]", false, ""),
        ("01", false, ""),
        ("-0", true, "-0"),
        ("-", false, ""),
        ("1.", false, ""),
        (".5", false, ""),
        ("1e", false, ""),
        ("1E+2", true, "1E+2"),
        ("\"\\u12\"", false, ""),
        ("\"a\\x\"", false, ""),
        ("\"a\\'\"", false, ""),
        ("\"tab\there\"", false, ""),
        ("\"\u{2028}\"", true, "\"\u{2028}\""),
        ("\u{feff}{}", false, ""),
        ("\u{a0}{}", false, ""),
        ("{\"a\":1}}", false, "{\"a\":1}"),
        ("nul", false, ""),
        ("nulll", false, "null"),
        ("true1", true, "true 1"),
        ("1true", false, ""),
        ("1\"a\"", false, ""),
        ("NaN", false, ""),
        ("-Infinity", false, ""),
        ("{\"a\":1 \"b\":2}", false, ""),
        ("{'a':1}", false, ""),
        ("{a:1}", false, ""),
        ("\"\\/\"", true, "\"/\""),
        ("1,2", false, "1"),
        ("{\"a\"/*c*/:/*c*/1/*c*/}", false, ""),
        ("{\"a\" /*c*/ :1}", false, ""),
        ("{\"a\": //c\n1}", true, "{\"a\":1}"),
        ("{/*c*/\"a\":1}", true, "{\"a\":1}"),
        ("[1/*c*/,/*c*/2/*c*/,/*c*/]", true, "[1,2]"),
        ("{\"a\":}", false, ""),
        ("{\"a\"}", false, ""),
        ("{\"a\":1,\"a\":2}", true, "{\"a\":1,\"a\":2}"),
        ("-1.5E-0", true, "-1.5E-0"),
        ("{\"a\":1}/*x", false, "{\"a\":1}"),
        ("{\"a\":1}//x", true, "{\"a\":1}"),
        ("1/x", false, "1"),
        ("{\"a\":1}  ,  {\"b\":2}", false, "{\"a\":1}"),
    ];
    for &(text, ok, want) in cases {
        let mut values = Vec::new();
        let result = read_values(text.as_bytes(), &mut values);
        let got: Vec<String> = values.iter().map(|v| v.to_string()).collect();
        assert_eq!(result.is_ok(), ok, "{text:?}: {result:?}");
        assert_eq!(got.join(" "), want, "{text:?}");
    }
    let nested = |open: &str, close: &str, n: usize| open.repeat(n) + &close.repeat(n);
    for (n, ok) in [(64, true), (65, false)] {
        assert_eq!(
            read_values(nested("[", "]", n).as_bytes(), &mut Vec::new()).is_ok(),
            ok
        );
        let objects = "{\"a\":".repeat(n - 1) + "[]" + &"}".repeat(n - 1);
        assert_eq!(read_values(objects.as_bytes(), &mut Vec::new()).is_ok(), ok);
    }
}

/// decimal.TryParse (invariant, leading sign and point) and JsonElement.TryGetDecimal, as .NET 10 gives them.
#[test]
fn decimals_as_dotnet() {
    let strings: &[(&str, Option<&str>)] = &[
        ("0", Some("0")),
        ("-0", Some("0")),
        ("+0", Some("0")),
        ("-0.00", Some("0.00")),
        ("0.0", Some("0.0")),
        ("1990.50", Some("1990.50")),
        ("1.", Some("1")),
        (".5", Some("0.5")),
        ("-.5", Some("-0.5")),
        ("+.5", Some("0.5")),
        (".", None),
        ("-", None),
        ("+", None),
        ("1-", None),
        ("00012.3400", Some("12.3400")),
        (
            "79228162514264337593543950335",
            Some("79228162514264337593543950335"),
        ),
        ("79228162514264337593543950336", None),
        (
            "79228162514264337593543950335.4",
            Some("79228162514264337593543950335"),
        ),
        ("79228162514264337593543950335.5", None),
        (
            "7922816251426433759354395033.55",
            Some("7922816251426433759354395034"),
        ),
        (
            "1.2345678901234567890123456789",
            Some("1.2345678901234567890123456789"),
        ),
        (
            "1.23456789012345678901234567895",
            Some("1.2345678901234567890123456790"),
        ),
        (
            "1.23456789012345678901234567885",
            Some("1.2345678901234567890123456788"),
        ),
        (
            "0.0000000000000000000000000001",
            Some("0.0000000000000000000000000001"),
        ),
        (
            "0.00000000000000000000000000001",
            Some("0.0000000000000000000000000000"),
        ),
        (
            "0.00000000000000000000000000005",
            Some("0.0000000000000000000000000000"),
        ),
        (
            "0.000000000000000000000000000051",
            Some("0.0000000000000000000000000001"),
        ),
        (
            "0.000000000000000000000000000000000000000001",
            Some("0.0000000000000000000000000000"),
        ),
        ("123456789012345678901234567890", None),
        (
            "12345678901234567890123456789.5",
            Some("12345678901234567890123456790"),
        ),
        (
            "9999999999999999999999999999.5",
            Some("10000000000000000000000000000"),
        ),
        ("99999999999999999999999999999.5", None),
        ("11111111111111111111111111111111111111", None),
        ("--1", None),
        ("1.2.3", None),
    ];
    for &(text, want) in strings {
        assert_eq!(
            Decimal::parse_invariant(text)
                .map(|d| d.to_string())
                .as_deref(),
            want,
            "{text}"
        );
    }
    let numbers: &[(&str, Option<&str>)] = &[
        ("0", Some("0")),
        ("-0", Some("0")),
        ("-0.0", Some("0.0")),
        ("1.50", Some("1.50")),
        ("1e3", Some("1000")),
        ("1E3", Some("1000")),
        ("1.5e1", Some("15")),
        ("1.50e1", Some("15.0")),
        ("1.5e-1", Some("0.15")),
        ("15e-1", Some("1.5")),
        ("1e28", Some("10000000000000000000000000000")),
        ("1e29", None),
        ("1e-28", Some("0.0000000000000000000000000001")),
        ("1e-29", Some("0.0000000000000000000000000000")),
        ("1e-30", Some("0.0000000000000000000000000000")),
        ("5e-29", Some("0.0000000000000000000000000000")),
        ("1e400", None),
        ("1e-400", Some("0.0000000000000000000000000000")),
        ("0e400", Some("0")),
        ("0e-400", Some("0.0000000000000000000000000000")),
        ("0.000e5", Some("0")),
        (
            "79228162514264337593543950335",
            Some("79228162514264337593543950335"),
        ),
        ("79228162514264337593543950336", None),
        (
            "1.23456789012345678901234567895",
            Some("1.2345678901234567890123456790"),
        ),
        (
            "100000000000000000000000000000e-2",
            Some("1000000000000000000000000000.0"),
        ),
        (
            "1.0000000000000000000000000000000000001",
            Some("1.0000000000000000000000000000"),
        ),
        ("2.5e0", Some("2.5")),
        ("-1.25E+2", Some("-125")),
    ];
    for &(text, want) in numbers {
        assert_eq!(
            Decimal::parse_json(text).map(|d| d.to_string()).as_deref(),
            want,
            "{text}"
        );
    }
    assert_eq!(
        parse_number("1 990,50").map(|d| d.to_string()).as_deref(),
        Some("1990.50")
    );
    assert_eq!(dec("1.50"), dec("1.5"));
    assert!(dec("-2") < dec("1.5"));
    assert_eq!(dec("12.5").to_f64(), 12.5);
}

/// Random texts read by System.Text.Json (a file made with a small .NET program: base64 text, 1 or 0 for read or
/// not, the values read): FHP_JSON_CASES=<file>.
#[test]
fn json_reader_cases_from_dotnet() {
    let Ok(path) = std::env::var("FHP_JSON_CASES") else {
        return;
    };
    fn b64(s: &str) -> Vec<u8> {
        let val = |c: u8| match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            _ => 63,
        };
        let b: Vec<u8> = s.bytes().filter(|&c| c != b'=').map(val).collect();
        let mut out = Vec::new();
        for chunk in b.chunks(4) {
            let n = chunk
                .iter()
                .enumerate()
                .fold(0u32, |n, (i, &v)| n | (v as u32) << (18 - 6 * i));
            for k in 0..chunk.len() - 1 {
                out.push((n >> (16 - 8 * k)) as u8);
            }
        }
        out
    }
    fn q(s: &str, out: &mut String) {
        out.push('"');
        for u in s.encode_utf16() {
            if !(32..=126).contains(&u) {
                out.push_str(&format!("\\u{u:04x}"));
            } else {
                out.push(u as u8 as char);
            }
        }
        out.push('"');
    }
    fn dump(v: &JsonValue, out: &mut String) {
        match v {
            JsonValue::Object(o) => {
                out.push('{');
                for (i, (n, x)) in o.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    q(n, out);
                    out.push(':');
                    dump(x, out);
                }
                out.push('}');
            }
            JsonValue::Array(a) => {
                out.push('[');
                for (i, x) in a.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    dump(x, out);
                }
                out.push(']');
            }
            JsonValue::String(s) => q(s, out),
            other => out.push_str(&other.to_string()),
        }
    }
    let text = fs::read_to_string(path).unwrap();
    let mut failed = Vec::new();
    for line in text.lines() {
        let mut parts = line.splitn(3, '\t');
        let (input, ok, want) = (
            parts.next().unwrap(),
            parts.next().unwrap(),
            parts.next().unwrap_or(""),
        );
        let bytes = b64(input);
        let mut values = Vec::new();
        let result = read_values(&bytes, &mut values);
        let got: Vec<String> = values
            .iter()
            .map(|v| {
                let mut s = String::new();
                dump(v, &mut s);
                s
            })
            .collect();
        if (ok == "1") != result.is_ok() || got.join(" ") != want {
            failed.push(format!(
                "{:?}: .NET {ok} {want:?}, here {:?} {:?}",
                String::from_utf8_lossy(&bytes),
                result,
                got.join(" ")
            ));
        }
    }
    eprintln!(
        "json cases: {} lines, {} mismatches",
        text.lines().count(),
        failed.len()
    );
    assert!(
        failed.is_empty(),
        "{}",
        failed[..failed.len().min(30)].join("\n")
    );
}
