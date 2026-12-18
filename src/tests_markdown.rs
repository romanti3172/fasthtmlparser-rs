//! Markdown: the cases of the .NET MarkdownTests (what every kind of element gives, what is escaped, the options
//! and the API), MarkdownHardeningTests (linear time on hostile markup, cut and random pages) and the Markdown
//! of the test pages as the .NET tests save it next to them (testdata/*/*.md).

use std::time::{Duration, Instant};

use crate::{by, html_to_markdown, html_to_markdown_with, Document, MarkdownOptions, Tag};

fn check(cases: &[(&str, &str)]) {
    let mut failed = Vec::new();
    for &(html, expected) in cases {
        let got = html_to_markdown(html);
        if got != expected {
            failed.push(format!(
                "{html:?}\n  got:      {got:?}\n  expected: {expected:?}"
            ));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

const CONVERTS_PARAGRAPHS_AND_LINE_BREAKS: &[(&str, &str)] = &[
    ("  lots   of\n\n spaces \r\n and\tnewlines  ", "lots of spaces and newlines"),
    ("<p>First</p><p>Second</p>", "First\n\nSecond"),
    ("<P class='a'>Upper</P><p>lower</p>", "Upper\n\nlower"),
    ("<p>a</p><p>&nbsp;</p><p>b</p>", "a\n\nb"),
    ("<div>One</div><div>Two</div><span>inline</span> <span>spans</span>", "One\n\nTwo\n\ninline spans"),
    ("Line one<br>Line two<BR/>Line three<br class='x'>Line four", "Line one  \nLine two  \nLine three  \nLine four"),
    ("a<br><br><br>b", "a\n\nb"),
    ("<p>a<br></p><p><br>b</p><br>c<br>", "a\n\nb\n\nc"),
    ("<div><div><div>deep</div></div></div><p></p><div> </div><section><article><header>H</header><footer>F</footer></article></section>", "deep\n\nH\n\nF"),
    ("<p>Text with <span>span</span><span>s</span> and <font>font</font>, <custom-el>custom</custom-el>.</p>", "Text with spans and font, custom."),
    ("one<hr>two<hr/>", "one\n\n---\n\ntwo\n\n---"),
    ("<h2>Title</h2>Body text", "## Title\n\nBody text"),
];

const DECLARATIONS_DO_NOT_HIDE_THE_PAGE: &[(&str, &str)] = &[
    ("<?xml version=\"1.0\"?><!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Strict//EN\" \"x\"><html><head><title>t</title></head><body><h1>Head</h1><p>a <b>b</b></p></body></html>", "# Head\n\na **b**"),
    ("<?xml version=\"1.0\"?><urlset><url><loc>a</loc></url></urlset>", "a"),
    ("<html><head><![if !IE]><link rel=\"stylesheet\" href=\"a.css\"><![endif]><title>x</title></head><body><p>t</p><?php echo 1; ?><p>u</p></body></html>", "t\n\nu"),
];

const CONVERTS_HEADINGS: &[(&str, &str)] = &[
    (
        "<h1>Title</h1><h2>Sub</h2><h6>Six</h6>text",
        "# Title\n\n## Sub\n\n###### Six\n\ntext",
    ),
    ("<h1>a<br>b</h1>", "# a b"),
    ("<h2> spaced \n  out </h2>", "## spaced out"),
    ("<h2><b>x</b></h2>", "## **x**"),
    (
        "<h2>Heading with <a href=\"/a\">link</a> and <code>code</code></h2><h3></h3><h4>C #</h4>",
        "## Heading with [link](/a) and `code`\n\n#### C \\#",
    ),
    (
        "<h3>1. Numbered # and - plain</h3>",
        "### 1. Numbered # and - plain",
    ),
    ("<ul><li><h3>in li</h3></li></ul>", "- ### in li"),
    ("<a href=\"/h\"><h2>linked</h2></a>", "## [linked](/h)"),
    (
        "<h2><img src=\"i.png\" alt=\"img\"></h2>",
        "## ![img](i.png)",
    ),
    (
        "<h2><div>block</div><p>inside</p></h2>after",
        "## block inside\n\nafter",
    ),
    ("<h7>seven</h7>", "seven"),
];

const CONVERTS_EMPHASIS: &[(&str, &str)] = &[
    ("Hello <b>bold</b>, <strong>strong</strong>, <i>italic</i>, <em>em</em>", "Hello **bold**, **strong**, *italic*, *em*"),
    ("<b>bold <i>both</i></b> <i>a</i><b>b</b> <b>a</b> <b>b</b> <b><b>x</b></b>", "**bold *both*** *a***b** **a** **b** **x**"),
    ("<p><b> bold </b>text<b>a</b><b>b</b> <i></i><b><i>both</i></b></p>", "**bold** text**ab** ***both***"),
    ("foo<b> bar </b>baz <b>  </b>x<b><br></b>y", "foo **bar** baz x  \ny"),
    ("<em>a<p>b</p>c</em>", "*a*\n\n*b*\n\n*c*"),
    ("in<b>tra</b>word", "in**tra**word"),
    ("<q>q</q> <s>s</s> <strike>strike</strike> <del>del</del> <ins>ins</ins> <u>u</u> <mark>mark</mark> <small>small</small> <var>v</var> <cite>c</cite> <abbr title=\"t\">abbr</abbr>", "\"q\" ~~s~~ ~~strike~~ ~~del~~ ins u mark small *v* *c* abbr"),
    ("H<sub>2</sub>O x<sup>2</sup>", "H<sub>2</sub>O x<sup>2</sup>"),
];

const CONVERTS_EMPHASIS_NEXT_TO_PUNCTUATION: &[(&str, &str)] = &[
    (
        "<b>Note:</b> text and <b>Note:</b>text",
        "**Note:** text and **Note:**<!---->text",
    ),
    (
        "foo<b>:</b>bar <b>a</b>b",
        "foo<!---->**:**<!---->bar **a**b",
    ),
    (
        "text<b>(bold)</b> and x<b><a href=\"/u\">link</a></b>y",
        "text<!---->**(bold)** and x<!---->**[link](/u)**<!---->y",
    ),
    (
        "这是<b>「重点」</b>内容",
        "这是<!---->**「重点」**<!---->内容",
    ),
    (
        "<b>foo:</b><i>bar</i> <b><i>x!</i></b>y a<del>(b)</del>c",
        "**foo:**<!---->*bar* ***x!***<!---->y a<!---->~~(b)~~<!---->c",
    ),
    (
        "<p>start <b>\"quoted\"</b> end. <b>!</b> <i>(x)</i>.</p><p><b>(at start)</b>z</p>",
        "start **\"quoted\"** end. **!** *(x)*.\n\n**(at start)**<!---->z",
    ),
    ("x<b><code>c</code></b>y", "x<!---->**`c`**<!---->y"),
];

const CONVERTS_LINKS: &[(&str, &str)] = &[
    ("<a href=\"https://example.com/a?b=1&amp;c=2\" title=\"The title\">link</a>.", "[link](https://example.com/a?b=1&c=2 \"The title\")."),
    ("<a>no href</a> <a href=\"\">empty</a> <a href=\"#\">hash</a> <a href=\"#frag\">frag</a> <a href=\"javascript:void(0)\">js</a> <a href=\"mailto:a@b.c\">mail</a>", "no href empty hash [frag](#frag) js [mail](mailto:a@b.c)"),
    ("<a href=\"/a b/c(d)\">spaces</a> <a href=\"/x)\">paren</a>", "[spaces](/a%20b/c(d)) [paren](/x%29)"),
    ("<a href=\"x\"><img src=\"i.png\" alt=\"a\"></a> <a href=\"outer\">out <a href=\"inner\">in</a></a> <a href=\"x\"></a>", "[![a](i.png)](x) [out in](outer)"),
    ("<a href=\"/t\" title='say \"hi\" \\ there'>t</a>", "[t](/t \"say \\\"hi\\\" \\\\ there\")"),
    ("Hello!<a href=\"/x\">link</a>", "Hello\\![link](/x)"),
    ("<a href=\"/u\">a ] b [ c</a>", "[a \\] b \\[ c](/u)"),
    ("<a href=\"/u\"> spaced </a>text", "[spaced](/u) text"),
    ("<a href=\"/card\"><div><h3>Card title</h3><p>Card text</p></div></a>", "### [Card title](/card)\n\n[Card text](/card)"),
];

const CONVERTS_IMAGES: &[(&str, &str)] = &[
    ("<img src=\"/i.png\" alt=\"An [alt] text\" title=\"T\">", "![An \\[alt\\] text](/i.png \"T\")"),
    ("<img src=\"a.png\" alt=\"line\nbreak\"> x <a href=\"/l\"><img src=\"b.png\"></a>", "![line break](a.png) x [![](b.png)](/l)"),
    ("<img data-src=\"lazy.jpg\" src=\"data:image/gif;base64,AAAA\"> <img src=\"data:image/gif;base64,AAAA\"><img alt=\"no src\">", "![](lazy.jpg)"),
    ("<img src=\"spacer.gif\" data-lazy-src=\"real.jpg\" alt=\"x\"> <img data-original=\"o.jpg\">", "![x](real.jpg) ![](o.jpg)"),
    ("<picture><source srcset=\"a.webp\"><img src=\"a.jpg\" alt=\"pic\"></picture>", "![pic](a.jpg)"),
    ("<figure><img src=\"f.png\" alt=\"fig\"><figcaption>Caption</figcaption></figure>", "![fig](f.png)\n\nCaption"),
];

const CONVERTS_LISTS: &[(&str, &str)] = &[
    ("<ul><li>one</li><li>two<ul><li>nested a</li><li>nested b</li></ul></li><li><p>para one</p><p>para two</p></li></ul><ol start=\"3\"><li>three</li><li>four</li></ol>", "- one\n- two\n  - nested a\n  - nested b\n- para one\n\n  para two\n\n3. three\n4. four"),
    ("<ul><li></li><li>a</li><li><ul><li>only nested</li></ul></li><li><p>p1</p></li><li><p>p2</p></li></ul>", "- a\n- - only nested\n- p1\n- p2"),
    ("<ol><li>1</li><li>2</li><li>3</li><li>4</li><li>5</li><li>6</li><li>7</li><li>8</li><li>9</li><li>ten<ul><li>nested</li></ul></li></ol>", "1. 1\n2. 2\n3. 3\n4. 4\n5. 5\n6. 6\n7. 7\n8. 8\n9. 9\n10. ten\n    - nested"),
    ("<ol start=\"0\"><li>zero</li></ol>", "0. zero"),
    ("<ul><li>item<ul><li>nested</li></ul>text after</li><li>next</li></ul><p>after list</p>", "- item\n  - nested\n\n  text after\n- next\n\nafter list"),
    ("<ol><li><p>Loose one</p><p>More</p></li><li>Two<ol><li>Sub<ul><li>Leaf</li></ul></li></ol></li></ol>", "1. Loose one\n\n   More\n2. Two\n   1. Sub\n      - Leaf"),
    ("<ul><li>a</li></ul><ul><li>b</li></ul><ul><li>c</li></ul>", "- a\n\n* b\n\n- c"),
    ("<ol><li>a</li></ol><ol><li>b</li></ol>", "1. a\n\n1) b"),
    ("<ul><li>a</li></ul><ol><li>b</li></ol><ul><li>c</li></ul><p>x</p><ul><li>d</li></ul>", "- a\n\n1. b\n\n- c\n\nx\n\n- d"),
    ("<ul><li>a<ul><li>n1</li></ul></li><li><ul><li>n2</li></ul></li></ul>", "- a\n  - n1\n- - n2"),
    ("<ul><li><input type=\"checkbox\" checked> done</li><li><input type=checkbox>todo</li><li>plain <input type=\"checkbox\"></li></ul>", "- [x] done\n- [ ] todo\n- plain"),
    ("<li>outside</li><menu><li>menu</li></menu>", "- outside\n\n- menu"),
    ("<ul><li>1. x</li><li># x</li><li>- x</li></ul>", "- 1\\. x\n- \\# x\n- \\- x"),
    ("<ul><li>[ ] not a task</li><li>x [x] y</li></ul><p>[ ] plain</p>", "- \\[ ] not a task\n- x \\[x] y\n\n[ ] plain"),
    ("<dl><dt>Term</dt><dd>Definition</dd><dt>Other</dt><dd>One</dd><dd>Two</dd></dl>", "Term\n: Definition\n\nOther\n: One\n: Two"),
    ("<ul><li><dl><dt>T</dt><dd>D</dd></dl></li></ul><dl><dt>alone</dt></dl>", "- T\n  : D\n\nalone"),
];

const CONVERTS_QUOTES: &[(&str, &str)] = &[
    ("<blockquote><p>Quote one</p><p>Quote two</p><ul><li>item</li></ul></blockquote>after", "> Quote one\n>\n> Quote two\n>\n> - item\n\nafter"),
    ("<blockquote>one<blockquote>two<blockquote>three</blockquote></blockquote><h2>H</h2></blockquote>", "> one\n>\n> > two\n> >\n> > > three\n>\n> ## H"),
    ("<ul><li>a<blockquote><ul><li>deep</li></ul><p>para</p></blockquote></li></ul>", "- a\n\n  > - deep\n  >\n  > para"),
    ("<blockquote>&gt; x<br>y</blockquote>", "> \\> x  \n> y"),
];

const CONVERTS_CODE: &[(&str, &str)] = &[
    ("Text <code>a `b` c</code> and <kbd>Ctrl</kbd> <samp>out</samp> <tt>tt</tt>", "Text ``a `b` c`` and `Ctrl` `out` `tt`"),
    ("x<code></code>y <code> </code> <code>a\nb</code> <a href=\"/u\"><code>in link</code></a>", "xy `a b` [`in link`](/u)"),
    ("<code>`tick`</code>", "`` `tick` ``"),
    ("<code>&lt;b&gt; *not* _md_ &amp;amp; <i>tags</i> gone</code>", "`<b> *not* _md_ &amp; tags gone`"),
    ("<pre><code class=\"language-csharp\">var x = 1;\nif (x &lt; 2) { }\n</code></pre>", "```csharp\nvar x = 1;\nif (x < 2) { }\n```"),
    ("<pre>\nfirst\n  second\n\nfourth</pre>", "```\nfirst\n  second\n\nfourth\n```"),
    ("<pre>a<br>b ``` c</pre>", "````\na\nb ``` c\n````"),
    ("<pre class=\"lang-js\">let x;</pre><pre class=\"brush language-&quot;x\">y</pre>", "```js\nlet x;\n```\n\n```\ny\n```"),
    ("<pre><code class=\"hljs language-python\"><span class=\"kw\">def</span> f(): <span>pass</span></code></pre>", "```python\ndef f(): pass\n```"),
    ("<blockquote><pre>line1\n\nline3</pre></blockquote><ul><li><pre>in li</pre></li></ul>", "> ```\n> line1\n>\n> line3\n> ```\n\n- ```\n  in li\n  ```"),
    ("<pre>one\r\ntwo\rthree</pre>", "```\none\ntwo\nthree\n```"),
    ("<pre></pre><pre>  \n </pre>x<xmp><b>raw</b></xmp>", "x\n\n```\n<b>raw</b>\n```"),
];

const CONVERTS_TABLES: &[(&str, &str)] = &[
    ("<table><thead><tr><th>Name</th><th>Price</th></tr></thead><tbody><tr><td>Tea</td><td>1 | 2</td></tr><tr><td colspan=\"2\">wide</td></tr></tbody></table>", "| Name | Price |\n| --- | --- |\n| Tea | 1 \\| 2 |\n| wide |  |"),
    ("<table><tr><th>A</th><th>B</th></tr><tr><td>1</td><td>2</td></tr></table>", "| A | B |\n| --- | --- |\n| 1 | 2 |"),
    ("<table><tr><td>a</td><td>b</td></tr><tr><td>c</td><td>d</td></tr></table>", "|  |  |\n| --- | --- |\n| a | b |\n| c | d |"),
    ("<table><tr><th>UPC</th><td>a897</td></tr><tr><th>Type</th><td>Books</td></tr></table>", "|  |  |\n| --- | --- |\n| UPC | a897 |\n| Type | Books |"),
    ("<table><caption>The <b>caption</b></caption><thead><tr><td>h1</td><td>h2</td><td>h3</td></tr></thead><tr><td><b>bold</b> <a href=\"/l\">link</a></td><td><code>a|b</code><br>line2</td><td><ul><li>x</li><li>y</li></ul></td></tr><tr><td></td><td><p>p1</p><p>p2</p></td></tr><tfoot><tr><td>f</td></tr></tfoot></table>", "The **caption**\n\n| h1 | h2 | h3 |\n| --- | --- | --- |\n| **bold** [link](/l) | `a\\|b`<br>line2 | - x<br>- y |\n|  | p1<br>p2 |  |\n| f |  |  |"),
    ("<table><tr><td rowspan=\"2\">A</td><td>B</td></tr><tr><td>C</td></tr><tr><td>D</td><td>E</td></tr></table>", "|  |  |\n| --- | --- |\n| A | B |\n|  | C |\n| D | E |"),
    ("<table><tr><th rowspan=\"2\">Name</th><th colspan=\"2\">Size</th></tr><tr><th>W</th><th>H</th></tr><tr><td>Box</td><td>1</td><td>2</td></tr></table>", "| Name | Size |  |\n| --- | --- | --- |\n|  | W | H |\n| Box | 1 | 2 |"),
    ("<table><td>x</td><td>y</td><tr><td>1</td><td>2</td><td>3</td></tr></table>", "|  |  |  |\n| --- | --- | --- |\n| x | y |  |\n| 1 | 2 | 3 |"),
    ("<table><tr><td>A<td>B<tr><td>C<td>D</table>after", "|  |  |\n| --- | --- |\n| A | B |\n| C | D |\n\nafter"),
    ("<b><table><tr><th>a</th><th>b</th></tr><tr><td>1</td><td>2</td></tr></table></b>text", "| **a** | **b** |\n| --- | --- |\n| **1** | **2** |\n\ntext"),
    ("<ol><li>one<pre>code\n  indented</pre></li><li>two<blockquote>quote</blockquote></li><li><table><tr><th>h1</th><th>h2</th></tr><tr><td>1</td><td>2</td></tr></table></li></ol>", "1. one\n\n   ```\n   code\n     indented\n   ```\n2. two\n\n   > quote\n3. | h1 | h2 |\n   | --- | --- |\n   | 1 | 2 |"),
    ("<table><tr><th>a</th><th>b</th></tr><tr><td><h3>H</h3><blockquote>q</blockquote><pre>c d</pre><hr>x</td><td>text <div>div</div> more</td></tr></table>", "| a | b |\n| --- | --- |\n| H<br>q<br>`c d`<br>x | text<br>div<br>more |"),
];

const CONVERTS_LAYOUT_TABLES: &[(&str, &str)] = &[
    ("<table><tr><td>only</td></tr><tr><td>column</td></tr></table>", "only\n\ncolumn"),
    ("<table><tr><td><p>left block</p></td><td><div>right block</div></td></tr></table>", "left block\n\nright block"),
    ("<table role=\"presentation\"><tr><td>a</td><td>b</td></tr><tr><td>c</td><td>d</td></tr></table>", "a\n\nb\n\nc\n\nd"),
    ("<table><tr><td><table><tr><td>inner 1</td><td>inner 2</td></tr><tr><td>x</td><td>y</td></tr></table></td><td><h2>Side</h2><p>layout</p></td></tr></table>", "|  |  |\n| --- | --- |\n| inner 1 | inner 2 |\n| x | y |\n\n## Side\n\nlayout"),
    ("<td>cell outside</td><tr><td>row outside</td></tr>", "cell outside\n\nrow outside"),
    ("<table></table><table><tr></tr></table>x", "x"),
];

const CONVERTS_ESCAPES: &[(&str, &str)] = &[
    ("<p>snake_case and _private and 2 * 3 and *star* and [1] and [x](y) and a < b and AT&amp;T &amp;copy; `code` ~approx ~~strike~~</p>", "snake_case and \\_private and 2 * 3 and \\*star\\* and [1] and [x\\](y) and a < b and AT&T \\&copy; \\`code\\` ~approx \\~\\~strike\\~\\~"),
    ("<p>C:\\path\\to and a\\*b and foo_ and _foo_bar_ and __init__ and * and **bold** and a*b*c</p>", "C:\\path\\to and a\\\\\\*b and foo\\_ and \\_foo_bar\\_ and \\_\\_init\\_\\_ and * and \\*\\*bold\\*\\* and a\\*b\\*c"),
    ("<p>[link]: http://x</p>", "[link\\]: http://x"),
    ("<p>![img](x) and &lt;div&gt; and &amp;amp; and 1) one</p>", "![img\\](x) and \\<div> and \\&amp; and 1) one"),
    ("<p>&lt;b&gt; &#42;star&#42; a&nbsp;b &#95;x&#95; &lt;3 &lt;/p&gt;</p>", "\\<b> \\*star\\* a b \\_x\\_ <3 \\</p>"),
    ("<p>http://example.com/a_b_c?x=1&y=2</p>", "http://example.com/a_b_c?x=1&y=2"),
    ("<p># not heading</p><p>- not list</p><p>1. not ordered</p><p>> not quote</p><p>+ plus</p><p>---</p><p>2024. Year</p>", "\\# not heading\n\n\\- not list\n\n1\\. not ordered\n\n\\> not quote\n\n\\+ plus\n\n\\---\n\n2024\\. Year"),
    ("<p>-5</p><p>- 5</p><p>+1</p><p>#hashtag</p><p>####### seven</p><p>12) x</p><p>1234567890. ten digits</p>", "-5\n\n\\- 5\n\n+1\n\n#hashtag\n\n####### seven\n\n12\\) x\n\n1234567890. ten digits"),
    ("<p>===</p><p>a | b</p><p>---|---</p><p>~~~</p><p>a ~ b</p>", "\\===\n\na | b\n\n\\---|---\n\n\\~\\~\\~\n\na ~ b"),
    ("a<br>- b<br>===<br>1. c<br>| - | - |", "a  \n\\- b  \n\\===  \n1\\. c  \n\\| - | - |"),
];

const CONVERTS_ONLY_WHAT_ABROWSER_SHOWS: &[(&str, &str)] = &[
    ("<html><head><title>T</title><meta charset=\"utf-8\"><style>p{}</style></head><body><select><option>opt</option></select><textarea>ta</textarea><svg><text>svg</text></svg><button>Button</button> <label>Label</label><template><p>t</p></template><noscript>ns</noscript><iframe>if</iframe>end</body></html>", "Button Labelend"),
    ("<div>One</div><script>var a = \"<p>no</p>\";</script><style>p > b {}</style><!-- <b>c</b> -->Two", "One\n\nTwo"),
    ("text <!-- c --> more</span> stray <span>unclosed", "text more stray unclosed"),
    ("<!DOCTYPE html><p>after doctype</p>", "after doctype"),
    ("<script>var first = 1;</script><style>p{}</style><title>T</title>the first tag of a page is not asked for", "the first tag of a page is not asked for"),
];

#[test]
fn converts_paragraphs_and_line_breaks() {
    check(CONVERTS_PARAGRAPHS_AND_LINE_BREAKS);
}

// The declaration, doctype, processing instructions and conditionals are leaves: the page is not inside a skipped tag.
#[test]
fn declarations_do_not_hide_the_page() {
    check(DECLARATIONS_DO_NOT_HIDE_THE_PAGE);
    for &(html, expected) in DECLARATIONS_DO_NOT_HIDE_THE_PAGE {
        assert_eq!(Document::parse(html).markdown(), expected, "{html}");
    }
}

#[test]
fn converts_headings() {
    check(CONVERTS_HEADINGS);
}

#[test]
fn converts_emphasis() {
    check(CONVERTS_EMPHASIS);
}

/// Markdown reads "**" as emphasis only when the chars around it allow it: not between a letter and a punctuation
/// char. There an empty comment is written next to it, which is punctuation and is not shown.
#[test]
fn converts_emphasis_next_to_punctuation() {
    check(CONVERTS_EMPHASIS_NEXT_TO_PUNCTUATION);
}

#[test]
fn converts_links() {
    check(CONVERTS_LINKS);
}

#[test]
fn converts_images() {
    check(CONVERTS_IMAGES);
}

#[test]
fn converts_lists() {
    check(CONVERTS_LISTS);
}

#[test]
fn converts_quotes() {
    check(CONVERTS_QUOTES);
}

#[test]
fn converts_code() {
    check(CONVERTS_CODE);
}

#[test]
fn converts_tables() {
    check(CONVERTS_TABLES);
}

/// A table that is not a table of data is written as the blocks in its cells.
#[test]
fn converts_layout_tables() {
    check(CONVERTS_LAYOUT_TABLES);
}

/// Text gets a backslash only where Markdown would read it as its own.
#[test]
fn converts_escapes() {
    check(CONVERTS_ESCAPES);
}

#[test]
fn converts_only_what_a_browser_shows() {
    check(CONVERTS_ONLY_WHAT_ABROWSER_SHOWS);
}

// ----- the API -----

#[test]
fn markdown_of_a_tag_is_the_tag_with_its_content() {
    let doc = Document::parse(
        r#"<div id="d"><h2>Title</h2><p>Some <a href="/x">link</a> and <img src="i.png" alt="pic"></p>
<ul><li>a</li><li>b</li></ul>
<table><tr><th>k</th><th>v</th></tr><tr><td>1</td><td>2</td></tr></table><br></div>"#,
    );
    let first = |t: Tag| doc.find(by(t)).unwrap().markdown();
    let last = |t: Tag| doc.find_all(by(t)).last().unwrap().markdown();

    assert_eq!(first(Tag::H2), "## Title");
    assert_eq!(first(Tag::A), "[link](/x)");
    assert_eq!(first(Tag::IMG), "![pic](i.png)");
    assert_eq!(first(Tag::P), "Some [link](/x) and ![pic](i.png)");
    assert_eq!(first(Tag::UL), "- a\n- b");
    assert_eq!(last(Tag::LI), "- b");
    assert_eq!(first(Tag::TABLE), "| k | v |\n| --- | --- |\n| 1 | 2 |");
    assert_eq!(last(Tag::TD), "2");
    assert_eq!(first(Tag::BR), "");

    // the document is the sum of its parts
    assert_eq!(first(Tag::DIV), doc.markdown());
    assert!(doc.markdown().starts_with("## Title\n\nSome [link](/x)"));
}

#[test]
fn markdown_of_nothing() {
    assert_eq!(html_to_markdown(""), "");
    assert_eq!(html_to_markdown("<br/>"), "");
    assert_eq!(html_to_markdown(" \n "), "");
    assert_eq!(html_to_markdown("<!-- only a comment -->"), "");
    assert_eq!(Document::parse("").markdown(), "");
    let doc = Document::parse("<p><!-- c --></p>");
    assert_eq!(doc.find(by(Tag::COMMENT)).unwrap().markdown(), "");
}

#[test]
fn links_and_images_are_absolute_when_the_page_has_a_url() {
    let html = "<a href='/a?x=1&amp;y=2'>root</a> <a href='b.html'>relative</a> <img src='i.png'> <a href='https://other.example/x'>other</a> <a href='#top'>top</a> <a href='#'>none</a>";

    let doc = Document::parse_with_url(html, "https://example.com/dir/page.html");
    let markdown = doc.markdown();
    assert_eq!(
        markdown,
        "[root](https://example.com/a?x=1&y=2) [relative](https://example.com/dir/b.html) ![](https://example.com/dir/i.png) \
         [other](https://other.example/x) [top](https://example.com/dir/page.html#top) none"
    );

    // the same addresses as href() / src()
    for link in doc.find_all(by(Tag::A)).into_iter().take(4) {
        assert!(
            markdown.contains(&format!("]({})", link.href())),
            "{}",
            link.href()
        );
    }
    assert!(markdown.contains(&format!("![]({})", doc.find(by(Tag::IMG)).unwrap().src())));

    // without a page URL the addresses stay as written
    assert_eq!(
        html_to_markdown(html),
        "[root](/a?x=1&y=2) [relative](b.html) ![](i.png) [other](https://other.example/x) [top](#top) none"
    );
}

/// A link that is a plain path is made absolute by putting it after the address of the site or of the folder,
/// any other one as href() resolves it: both ways have to give the same address for every link and page URL.
#[test]
fn links_are_the_addresses_of_href() {
    let pages = [
        "https://example.com",
        "https://example.com/",
        "https://example.com/dir/page.html",
        "https://example.com/dir/",
        "https://example.com/a/b/c?q=1#frag",
        "http://EXAMPLE.com:8080/Dir/Page",
        "https://example.com/caf%C3%A9/my%20page.html",
        "https://example.com/dir/(x)/page",
        "https://user@example.com/a/",
        "file:///C:/dir/page.html",
        "about:blank",
        "not a url",
        "",
    ];
    let links = [
        "b.html",
        "/a/b",
        "a/b/c.html?x=1&y=2#top",
        "/",
        "/a/",
        "a",
        "a.b.c/d-e_f~g",
        "/search?q=a+b,c;d",
        "x#f",
        "/a?b#c",
        "page-2.html",
        "catalogue/category/books_1/index.html",
        "media/cache/2c/da/2cdad67c44b002e7ead0cc35693c0e8b.jpg",
        // not plain paths: these are resolved as href() resolves them
        "../up.html",
        "./here.html",
        "a/../b",
        "a/./b",
        "/a/.hidden",
        "a//b",
        "//other.example/x",
        "?q=1",
        "#top",
        "a.",
        "a./b",
        "a?",
        "a#",
        "a%20b",
        "a b",
        "a:b",
        "mailto:x@y.z",
        "tel:+1-234",
        "HTTPS://Other.example/X",
        "ftp://f.example/a",
        "/a\\b",
        "é",
        "a(b)c",
        "a.?b",
        "a.#b",
        "/a/b/",
        "A/B",
        "0",
        "~user/x",
        "a=b",
        "a&b",
        "-a",
        "_a",
        ".a",
        "..a",
    ];

    for page in pages {
        let html: String = links
            .iter()
            .map(|l| format!("<a href=\"{l}\">x</a> <img src=\"{l}\">\n"))
            .collect();
        let doc = Document::parse_with_url(html, page);
        let markdown = doc.markdown();
        let lines: Vec<&str> = markdown.split([' ', '\n']).collect();
        let anchors = doc.find_all(by(Tag::A));
        let images = doc.find_all(by(Tag::IMG));
        assert_eq!(lines.len(), 2 * links.len(), "{page}");

        for i in 0..links.len() {
            // an address is written with "%20" for a space and without unpaired parentheses; none of these has them
            let href = anchors[i].href().replace(' ', "%20").replace('\\', "%5C");
            let src = images[i].src().replace(' ', "%20").replace('\\', "%5C");
            assert_eq!(
                lines[2 * i],
                format!("[x]({href})"),
                "{} on {page}",
                links[i]
            );
            assert_eq!(
                lines[2 * i + 1],
                format!("![]({src})"),
                "{} on {page}",
                links[i]
            );
        }
    }
}

#[test]
fn markdown_options() {
    let doc = Document::parse("<p>See <a href=\"/a\" title=\"t\">the <b>link</b></a> and <img src=\"i.png\" alt=\"pic\">.</p><a href=\"/c\"><img src=\"c.png\"></a>");
    let options = |links, images| MarkdownOptions { links, images };

    assert_eq!(
        doc.markdown(),
        "See [the **link**](/a \"t\") and ![pic](i.png).\n\n[![](c.png)](/c)"
    );
    assert_eq!(
        doc.markdown_with(options(false, true)),
        "See the **link** and ![pic](i.png).\n\n![](c.png)"
    );
    assert_eq!(
        doc.markdown_with(options(true, false)),
        "See [the **link**](/a \"t\") and ."
    );
    assert_eq!(
        doc.markdown_with(options(false, false)),
        "See the **link** and ."
    );
    assert_eq!(
        doc.find(by(Tag::P))
            .unwrap()
            .markdown_with(options(false, false)),
        "See the **link** and ."
    );
    assert_eq!(MarkdownOptions::default(), options(true, true));
    assert_eq!(
        html_to_markdown_with("<a href=\"/a\">a</a>", options(false, true)),
        "a"
    );
}

#[test]
fn markdown_of_the_head_is_empty_but_a_title_asked_for_gives_its_text() {
    let doc = Document::parse("<html><head><title>The &amp; title</title><script>var x;</script></head><body><p>body</p></body></html>");

    assert_eq!(doc.markdown(), "body");
    assert_eq!(doc.find(by(Tag::HEAD)).unwrap().markdown(), "");
    assert_eq!(doc.find(by(Tag::TITLE)).unwrap().markdown(), "The & title");
}

// ----- the test pages -----

pub(crate) const FIXTURES: [(&str, &str); 14] = [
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

pub(crate) fn read_fixture(path: &str) -> String {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("testdata")
        .join(path);
    String::from_utf8(std::fs::read(file).unwrap()).unwrap()
}

/// The Markdown of every test page, as the .NET tests save it next to the page.
#[test]
fn pages_give_the_saved_markdown() {
    for (path, url) in FIXTURES {
        let markdown = Document::parse_with_url(read_fixture(path), url).markdown();
        let saved = read_fixture(&path.replace(".html", ".md")).replace("\r\n", "\n");
        assert_eq!(markdown, saved.trim_end_matches('\n'), "{path}");
    }
}

// ----- hostile, broken and random markup -----

const MANY: usize = 100_000;

/// Markup on which a naive conversion takes quadratic time, recursion as deep as the page, or megabytes of padding.
fn hostile() -> Vec<(&'static str, String)> {
    let r = |s: &str, n: usize| s.repeat(n);
    vec![
        (
            "deep quotes",
            r("<blockquote>", MANY) + "x" + &r("</blockquote>", MANY),
        ),
        ("deep lists", r("<ul><li>", MANY) + "x"),
        ("deep lists with text", r("<ol start=999999999><li>a", MANY)),
        ("deep definitions", r("<dl><dd>a", MANY)),
        ("deep bold", r("<b>", MANY) + "x" + &r("</b>", MANY)),
        ("deep divs", r("<div>", MANY) + "x" + &r("</div>", MANY)),
        ("headings in headings", r("<h1>", MANY) + "x"),
        (
            "pairs over many blocks",
            "<b><i><del><q><sub><sup><a href=x>".to_string() + &r("<p>a</p>", MANY),
        ),
        ("unclosed links", r("<a href=x>y", MANY)),
        (
            "line breaks",
            r("<br>", MANY) + "x" + &r("<p><br>a<br></p>", MANY),
        ),
        ("stray end tags", r("</div></p></b>", MANY)),
        ("special chars", r("&amp;*_[]`<~|\\#-+>1.", MANY)),
        (
            "special chars at block starts",
            r("<p># - + > 1. ===</p><li>---</li>", MANY),
        ),
        ("code spans", r("<code>`</code><code>a|b</code>", MANY)),
        (
            "long runs of backticks",
            "<code>".to_string()
                + &r("`", MANY)
                + "</code><pre>"
                + &r("`", MANY)
                + "\n"
                + &r("`\n", MANY)
                + "</pre>",
        ),
        ("pre in pre", r("<pre>", MANY) + "x"),
        ("a table per cell", r("<table><tr><td>", MANY / 4) + "x"),
        (
            "many rows",
            "<table>".to_string() + &r("<tr><td>a<td>b", MANY) + "</table>",
        ),
        (
            "wide cells",
            r("<table><tr><td colspan=1000>a<td>b</table>", MANY / 10),
        ),
        (
            "wide and tall cells",
            "<table><tr>".to_string()
                + &r("<td rowspan=65534 colspan=1000>a", 50)
                + &r("<tr><td>c", MANY)
                + "</table>",
        ),
        (
            "a tall cell in every row",
            "<table>".to_string() + &r("<tr><td rowspan=65534>a<td>b", MANY / 10) + "</table>",
        ),
        (
            "rows of growing width",
            "<table>".to_string()
                + &(1..=400)
                    .map(|n| "<tr>".to_string() + &r("<td>a", n))
                    .collect::<String>()
                + "</table>",
        ),
        (
            "lists in cells",
            "<table><tr><td>a<td>".to_string() + &r("<ul><li>x", MANY / 10) + "</table>",
        ),
        (
            "captions",
            "<table>".to_string() + &r("<caption>c</caption>", MANY) + "<tr><td>a<td>b</table>",
        ),
        (
            "images",
            r("<img src='a b(c' alt='[x]' title='\"t\"'>", MANY),
        ),
        (
            "long attribute values",
            "<a href=\"".to_string()
                + &r("a(", MANY)
                + "\" title=\""
                + &r("\"\\", MANY)
                + "\">x</a>",
        ),
    ]
}

#[test]
fn hostile_markup_is_converted_in_linear_time() {
    for (name, html) in hostile() {
        let doc = Document::parse(html.as_str());
        let start = Instant::now();
        let markdown = doc.markdown();
        let again = doc.markdown();
        let took = start.elapsed();

        // milliseconds when linear; a quadratic run takes minutes
        assert!(
            took < Duration::from_secs(5),
            "{name}: converted twice in {took:?}"
        );
        // What a page can grow by most is the prefix of nested quotes and lists, at most 64 chars before every line,
        // also before the blank line between two paragraphs: some 130 chars for "<p>x".
        assert!(
            markdown.len() <= 40 * html.len() + 4096,
            "{name}: {} bytes of HTML gave {} of Markdown",
            html.len(),
            markdown.len()
        );
        assert_eq!(markdown, again, "{name}");
    }
}

#[test]
fn deep_nesting_is_indented_up_to_a_limit() {
    // 40 lists in each other: the first 32 are indented by two chars each, the rest stay at that depth
    let deep = html_to_markdown(&"<ul><li>level".repeat(40));
    let lines: Vec<&str> = deep.split('\n').collect();
    assert_eq!(lines.len(), 40);
    assert_eq!(lines[0], "- level");
    assert_eq!(lines[31], " ".repeat(62) + "- level");
    assert_eq!(lines[32], " ".repeat(64) + "level");
    assert_eq!(lines[39], " ".repeat(64) + "level");

    // lists numbered from 999,999,999: eleven chars each, so five of them fit
    let wide = html_to_markdown(&("<ol start=999999999><li>n".repeat(8) + &"<br>line".repeat(3)));
    assert!(wide.split('\n').all(|line| line.len() <= 64 + 16), "{wide}");
    assert!(wide.contains(&(" ".repeat(44) + "999999999. n")));
}

#[test]
fn hostile_markup_keeps_its_text() {
    // what is too deep to be indented or too wide to be a table is still there
    assert!(
        html_to_markdown(&("<blockquote><ul><li>".repeat(5000) + "the text")).contains("the text")
    );
    assert!(html_to_markdown(
        &("<table><tr><td colspan=1000>a<td>b</table>".repeat(5000) + "the text")
    )
    .contains("the text"));

    let wide = html_to_markdown(
        &("<table><tr>".to_string()
            + &"<td rowspan=65534 colspan=1000>a".repeat(50)
            + &"<tr><td>cell".repeat(1000)
            + "</table>"),
    );
    assert_eq!(wide.matches("cell").count(), 1000);
}

/// A small generator of the same numbers on every run.
struct Random(u64);

impl Random {
    fn next(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

fn ends_clean(markdown: &str) -> bool {
    !markdown.starts_with('\n') && !markdown.ends_with('\n') && !markdown.ends_with(' ')
}

#[test]
fn page_cut_anywhere_is_converted() {
    // a page that was not loaded to its end, cut inside a tag, an attribute, an entity, a table
    for (path, _) in FIXTURES {
        let html = read_fixture(path);
        let mut random = Random(html.len() as u64 | 1);
        for _ in 0..60 {
            let mut cut = random.next(html.len());
            while !html.is_char_boundary(cut) {
                cut -= 1;
            }
            let markdown = html_to_markdown(&html[..cut]);
            assert!(ends_clean(&markdown), "{path} cut at {cut}");
        }
    }
}

const PIECES: &[&str] = &[
    "<div>",
    "</div>",
    "<p>",
    "</p>",
    "<h1>",
    "</h1>",
    "<h3>",
    "</h3>",
    "<blockquote>",
    "</blockquote>",
    "<ul>",
    "</ul>",
    "<ol>",
    "</ol>",
    "<li>",
    "</li>",
    "<dl>",
    "<dt>",
    "<dd>",
    "</dl>",
    "<pre>",
    "</pre>",
    "<hr>",
    "<br>",
    "<b>",
    "</b>",
    "<i>",
    "</i>",
    "<del>",
    "</del>",
    "<a href=\"/u\">",
    "<a href='x y(z'>",
    "</a>",
    "<code>",
    "</code>",
    "<span>",
    "</span>",
    "<q>",
    "</q>",
    "<sub>",
    "</sub>",
    "<img src=\"i.png\" alt=\"a]b\">",
    "<input type=checkbox>",
    "<table>",
    "</table>",
    "<tr>",
    "</tr>",
    "<td>",
    "</td>",
    "<th>",
    "<td colspan=3 rowspan=2>",
    "<caption>",
    "<thead>",
    "</thead>",
    "<script>",
    "</script>",
    "<!-- c -->",
    "<svg>",
    "</svg>",
    "<x-y>",
    "</x-y>",
    "<",
    ">",
    "</",
    "<a href=",
    "text",
    " ",
    "\n",
    "word ",
    "1. ",
    "- ",
    "# ",
    "> ",
    "*",
    "_",
    "`",
    "[x]",
    "(y)",
    "|",
    "~~",
    "\\",
    "&amp;",
    "&lt;b&gt;",
    "&#42;",
    "&nbsp;",
    "---",
    "é",
    "日本",
    "😀",
];

#[test]
fn random_markup_is_converted() {
    let mut random = Random(20261120);
    for _ in 0..4000 {
        let length = 1 + random.next(79);
        let source: String = (0..length)
            .map(|_| PIECES[random.next(PIECES.len())])
            .collect();
        let doc = Document::parse(source.as_str());
        let markdown = doc.markdown();

        // no line break at the ends, no line that ends with a space other than the two of a line break
        assert!(ends_clean(&markdown), "{source:?}");
        if !markdown.contains("```") {
            // the lines of a code block are as they are written in the page
            for line in markdown.split('\n') {
                assert!(
                    !(line.ends_with(' ') && !line.ends_with("  ")) && !line.ends_with("   "),
                    "a line ends with a space: [{line}]\n{source:?}"
                );
            }
        }

        // every tag gives the same Markdown again (nothing is left over from one conversion to the next)
        for n in doc.nodes().take(5) {
            assert_eq!(n.markdown(), n.markdown(), "{source:?}");
        }
    }
}
