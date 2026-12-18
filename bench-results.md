Windows 10, AMD Ryzen 7 3800X, rustc 1.100.0, `cargo run --release` in bench/ (2026-11-17).

| task | library | time | throughput |
|---|---|---:|---:|
| parse quotes 11 KB | fasthtmlparser | 16.6 µs | 682 MB/s |
| parse quotes 11 KB | scraper (html5ever) | 366.7 µs | 31 MB/s |
| parse quotes 11 KB | tl | 38.2 µs | 297 MB/s |
| parse quotes 11 KB | skyscraper | 458.0 µs | 25 MB/s |
| parse laptops 38 KB | fasthtmlparser | 52.3 µs | 739 MB/s |
| parse laptops 38 KB | scraper (html5ever) | 1130.8 µs | 34 MB/s |
| parse laptops 38 KB | tl | 153.4 µs | 252 MB/s |
| parse laptops 38 KB | skyscraper | 1223.9 µs | 32 MB/s |
| parse books 51 KB | fasthtmlparser | 58.4 µs | 916 MB/s |
| parse books 51 KB | scraper (html5ever) | 1546.1 µs | 35 MB/s |
| parse books 51 KB | tl | 111.1 µs | 482 MB/s |
| parse books 51 KB | skyscraper | 1368.2 µs | 39 MB/s |
| parse books x10 510 KB | fasthtmlparser | 578.3 µs | 926 MB/s |
| parse books x10 510 KB | scraper (html5ever) | 15233.0 µs | 35 MB/s |
| parse books x10 510 KB | tl | 1976.2 µs | 271 MB/s |
| parse books x10 510 KB | skyscraper | 14789.0 µs | 36 MB/s |
| parse books, no </li> </p> | fasthtmlparser | 60.1 µs | 880 MB/s |
| parse books, no </li> </p> | scraper (html5ever) | 1584.8 µs | 33 MB/s |
| parse books, no </li> </p> | tl | 110.1 µs | 480 MB/s |
| parse books, no </li> </p> | skyscraper | 1263.1 µs | 42 MB/s |
| scrape 20 books | fasthtmlparser find | 74.6 µs |  |
| scrape 20 books | fasthtmlparser CSS | 82.7 µs |  |
| scrape 20 books | fasthtmlparser XPath | 194.5 µs |  |
| scrape 20 books | scraper CSS | 1619.2 µs |  |
| scrape 20 books | tl CSS | 171.8 µs |  |
| scrape 20 books | skyscraper XPath | 2034.7 µs |  |
| scrape 10 quotes | fasthtmlparser find | 30.1 µs |  |
| scrape 10 quotes | fasthtmlparser CSS | 30.8 µs |  |
| scrape 10 quotes | scraper CSS | 405.0 µs |  |

`cargo run --release -- --markdown` (2026-12-18, rustc 1.100.0): parse + convert; allocated = all memory asked for during one call, peak = the most held at once.

| HTML → Markdown | library | time | throughput | allocated | peak |
|---|---|---:|---:|---:|---:|
| quotes 11 KB | fasthtmlparser (parse + markdown) | 59.9 µs | 190 MB/s | 22 KB | 22 KB |
| quotes 11 KB | htmd | 469.5 µs | 24 MB/s | 162 KB | 112 KB |
| quotes 11 KB | html2md | 696.0 µs | 16 MB/s | 182 KB | 112 KB |
| laptops 38 KB | fasthtmlparser (parse + markdown) | 131.1 µs | 295 MB/s | 71 KB | 71 KB |
| laptops 38 KB | htmd | 1379.4 µs | 28 MB/s | 497 KB | 380 KB |
| laptops 38 KB | html2md | 1848.8 µs | 21 MB/s | 504 KB | 303 KB |
| books 51 KB | fasthtmlparser (parse + markdown) | 191.1 µs | 280 MB/s | 97 KB | 96 KB |
| books 51 KB | htmd | 1765.1 µs | 30 MB/s | 639 KB | 420 KB |
| books 51 KB | html2md | 2639.4 µs | 20 MB/s | 651 KB | 400 KB |
| books x10 510 KB | fasthtmlparser (parse + markdown) | 1862.4 µs | 287 MB/s | 961 KB | 958 KB |
| books x10 510 KB | htmd | 19451.2 µs | 28 MB/s | 5669 KB | 3605 KB |
| books x10 510 KB | html2md | 27671.0 µs | 19 MB/s | 6354 KB | 3934 KB |

`cargo run --release -- --sanitize` (2026-12-18, rustc 1.100.0): parse + sanitize with the default options; ammonia 4 with its default builder (`ammonia::clean`).

| Sanitize | library | time | throughput | allocated | peak |
|---|---|---:|---:|---:|---:|
| comment 1 KB | fasthtmlparser (parse + sanitize) | 7.4 µs | 109 MB/s | 4 KB | 4 KB |
| comment 1 KB | ammonia (default) | 50.2 µs | 16 MB/s | 13 KB | 10 KB |
| quotes 11 KB | fasthtmlparser (parse + sanitize) | 78.1 µs | 145 MB/s | 30 KB | 29 KB |
| quotes 11 KB | ammonia (default) | 519.5 µs | 22 MB/s | 143 KB | 111 KB |
| laptops 38 KB | fasthtmlparser (parse + sanitize) | 177.3 µs | 218 MB/s | 94 KB | 91 KB |
| laptops 38 KB | ammonia (default) | 1564.0 µs | 25 MB/s | 373 KB | 293 KB |
| books 51 KB | fasthtmlparser (parse + sanitize) | 217.7 µs | 246 MB/s | 130 KB | 124 KB |
| books 51 KB | ammonia (default) | 2130.4 µs | 25 MB/s | 548 KB | 438 KB |
| books x10 510 KB | fasthtmlparser (parse + sanitize) | 2053.5 µs | 261 MB/s | 1282 KB | 1221 KB |
| books x10 510 KB | ammonia (default) | 20979.1 µs | 26 MB/s | 5251 KB | 4250 KB |

`cargo run --release -- --jsonld` (2026-12-18, rustc 1.100.0): from the HTML string to the JSON of the
`<script type="application/ld+json">` blocks. fasthtmlparser: `Document::parse_with_url` + `json_ld()` (repairs, opens
"@graph", makes the items); the others select the blocks (`script[type='application/ld+json']`) and read each with
`serde_json::from_str::<Value>` after trimming it and taking off CDATA. The product block is the one of the .NET
benchmark (JsonLdBenchmarks.cs); the shop graph is a Yoast-style `@graph` (web page, image, breadcrumbs, site,
organization, product with offers) and a second breadcrumb block.

| JSON-LD | library | time | throughput | allocated | peak |
|---|---|---:|---:|---:|---:|
| books 51 KB + product block | fasthtmlparser (parse only) | 90.8 µs | 592 MB/s | 69 KB | 69 KB |
| books 51 KB + product block | fasthtmlparser (parse + json_ld) | 98.6 µs | 545 MB/s | 70 KB | 70 KB |
| books 51 KB + product block | scraper + serde_json | 2326.4 µs | 23 MB/s | 468 KB | 422 KB |
| books 51 KB + product block | tl + serde_json | 201.9 µs | 266 MB/s | 344 KB | 344 KB |
| books 55 KB + shop graph (2 blocks) | fasthtmlparser (parse only) | 91.0 µs | 624 MB/s | 72 KB | 72 KB |
| books 55 KB + shop graph (2 blocks) | fasthtmlparser (parse + json_ld) | 141.9 µs | 401 MB/s | 85 KB | 84 KB |
| books 55 KB + shop graph (2 blocks) | scraper + serde_json | 2262.8 µs | 25 MB/s | 497 KB | 448 KB |
| books 55 KB + shop graph (2 blocks) | tl + serde_json | 244.6 µs | 232 MB/s | 362 KB | 362 KB |

`FHP_READABILITY_PAGES=<mozilla/readability>/test/test-pages cargo run --release -- --readability` (2026-12-18, rustc 1.100.0): parse + `article()`; allocated = all memory asked for during one call, peak = the most held at once.

| Article (parse + extract) | library | time | throughput | allocated | peak |
|---|---|---:|---:|---:|---:|
| ars-1 54 KB | fasthtmlparser | 518.2 µs | 108 MB/s | 217 KB | 178 KB |
| ars-1 54 KB | dom_smoothie | 2177.2 µs | 26 MB/s | 566 KB | 455 KB |
| ars-1 54 KB | readability | 2965.0 µs | 19 MB/s | 529 KB | 324 KB |
| medium-1 116 KB | fasthtmlparser | 1277.1 µs | 94 MB/s | 415 KB | 314 KB |
| medium-1 116 KB | dom_smoothie | 4821.4 µs | 25 MB/s | 863 KB | 548 KB |
| medium-1 116 KB | readability | 6034.8 µs | 20 MB/s | 887 KB | 509 KB |
| wikipedia 238 KB | fasthtmlparser | 5419.5 µs | 45 MB/s | 1792 KB | 1188 KB |
| wikipedia 238 KB | dom_smoothie | 14051.9 µs | 17 MB/s | 3114 KB | 2078 KB |
| wikipedia 238 KB | readability | 33513.9 µs | 7 MB/s | 3683 KB | 2081 KB |
| nytimes-1 301 KB | fasthtmlparser | 2196.7 µs | 141 MB/s | 949 KB | 806 KB |
| nytimes-1 301 KB | dom_smoothie | 10464.7 µs | 30 MB/s | 2594 KB | 2256 KB |
| nytimes-1 301 KB | readability | 15065.7 µs | 21 MB/s | 2618 KB | 1558 KB |
| all 130 pages, 25117 KB | fasthtmlparser | 162006.1 µs | 159 MB/s | 74177 KB | 4639 KB |
| all 130 pages, 25117 KB | dom_smoothie | 668616.6 µs | 38 MB/s | 173655 KB | 8463 KB |
| all 130 pages, 25117 KB | readability | 1169317.6 µs | 22 MB/s | 172761 KB | 8604 KB |
| all 130 pages, 25117 KB | fasthtmlparser is_probably_readable | 38034.3 µs | 676 MB/s | 28634 KB | 1678 KB |
