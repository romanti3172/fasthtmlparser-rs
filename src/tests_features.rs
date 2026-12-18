//! The features built on the parser, compared with what z3l.FastHtmlParser (.NET) makes of the same pages
//! (tools/conformance/Features.cs; the format is described in tools/conformance/README.md). Tags are named by their
//! index in document order, positions are UTF-8 byte offsets. Two sets of pages: the parser's conformance pages
//! (testdata/conformance/input, expected in testdata/features/expected-conformance) and the pages made from the
//! .NET feature tests (testdata/features/input, expected in testdata/features/expected).

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::Document;

/// The page URL the .NET dump uses (tools/conformance/Features.cs).
const PAGE_URL: &str = "https://Example.com:443/catalog/page-1.html?sort=asc#top";

/// The input dir and the expected dir of each set.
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

fn clip(v: &Value) -> String {
    let s = v.to_string();
    if s.len() > 2000 {
        let mut end = 2000;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}...", &s[..end])
    } else {
        s
    }
}

/// What Features.cs writes for attributes, forms and formOf, in the same shape.
fn dump_attributes_and_forms(doc: &Document) -> (Value, Value, Value) {
    let mut attributes = Vec::new();
    for n in doc.nodes() {
        let list = n.attributes();
        if list.is_empty() {
            continue;
        }
        let row: Vec<Value> = list
            .iter()
            .map(|a| json!([a.name, a.value, a.body(), a.has_value()]))
            .collect();
        attributes.push(json!([n.index(), row]));
    }

    let pairs = |fields: Vec<(String, String)>| -> Value {
        Value::Array(fields.into_iter().map(|(n, v)| json!([n, v])).collect())
    };
    let mut forms = Vec::new();
    for form in doc.forms() {
        let controls = form.controls();
        let by_submitter: Vec<Value> = controls
            .iter()
            .map(|&c| json!([c.index(), pairs(form.fields(Some(c)))]))
            .collect();
        forms.push(json!({
            "tag": form.node().index(),
            "action": form.action(),
            "method": form.method(),
            "enctype": form.enctype(),
            "controls": controls.iter().map(|c| c.index()).collect::<Vec<_>>(),
            "fields": pairs(form.fields(None)),
            "fieldsBySubmitter": by_submitter,
        }));
    }

    let form_of: Vec<Value> = doc
        .nodes()
        .filter_map(|n| n.form().map(|f| json!([n.index(), f.node().index()])))
        .collect();
    (
        Value::Array(attributes),
        Value::Array(forms),
        Value::Array(form_of),
    )
}

#[test]
fn attributes_and_forms_as_dotnet() {
    let (mut pages, mut attributes, mut forms, mut form_of) = (0, 0, 0, 0);
    let mut failed = Vec::new();
    for (input, expected) in SETS {
        let files = json_files(&root().join(expected));
        assert!(!files.is_empty(), "no expected data in {expected}");
        for file in files {
            let name = file.file_stem().unwrap().to_string_lossy().into_owned();
            let source = fs::read(root().join(input).join(format!("{name}.html"))).unwrap();
            let want: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
            let doc = Document::parse_with_url(String::from_utf8(source).unwrap(), PAGE_URL);
            let (a, f, o) = dump_attributes_and_forms(&doc);
            pages += 1;

            let mut problems = Vec::new();
            for (field, got, count) in [
                ("attributes", a, &mut attributes),
                ("forms", f, &mut forms),
                ("formOf", o, &mut form_of),
            ] {
                let w = &want[field];
                *count += w.as_array().map_or(0, |l| l.len());
                if &got != w {
                    problems.push(format!(
                        "{field}:\n  rust: {}\n  .net: {}",
                        clip(&got),
                        clip(w)
                    ));
                }
            }
            if !problems.is_empty() {
                failed.push(format!("{}:\n{}", file.display(), problems.join("\n")));
            }
        }
    }
    println!(
        "{pages} pages: {attributes} tags with attributes, {forms} forms, {form_of} tags with a form"
    );
    assert!(
        failed.is_empty(),
        "{} of {pages} pages differ:\n{}",
        failed.len(),
        failed.join("\n\n")
    );
}
