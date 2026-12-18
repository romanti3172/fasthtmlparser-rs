# Builds the input pages for the feature conformance data (attributes, forms, Markdown, Sanitize, JSON-LD,
# Article) from the string literals of the .NET tests of those features, plus a few pages written here:
#   python make_feature_inputs.py <z3l.FastHtmlParser checkout> <output dir>
# Every literal that looks like HTML becomes one page (features-<suite>-NNN.html); a JSON literal of the JSON-LD
# tests is put into a <script type="application/ld+json"> block. Literals joined with "+" are read as one.
# Interpolated strings ($"...") are left out. The pages are inputs only: what the .NET library makes of them is
# written by Program.cs (--features), so the meaning of each test does not matter here.
import os, re, sys, hashlib

fhp, out = sys.argv[1], sys.argv[2]
os.makedirs(out, exist_ok=True)
for old in os.listdir(out):
    if old.startswith('features-') and old.endswith('.html'):
        os.remove(os.path.join(out, old))

SUITES = {
    'attributes': ['CoreApiTests.cs'],
    'forms': ['FormTests.cs'],
    'markdown': ['MarkdownTests.cs', 'MarkdownHardeningTests.cs'],
    'sanitize': ['SanitizerTests.cs'],
    'jsonld': ['JsonLdTests.cs'],
    'article': ['ArticleTests.cs'],
}

ESC = {'n': '\n', 'r': '\r', 't': '\t', '0': '\0', '"': '"', "'": "'", '\\': '\\', 'a': '\a', 'b': '\b', 'f': '\f', 'v': '\v'}


def literals(src):
    """C# string literals in order: (start, end, value, interpolated)."""
    i, n = 0, len(src)
    while i < n:
        c = src[i]
        if src.startswith('//', i):
            i = src.find('\n', i)
            if i < 0: return
            continue
        if src.startswith('/*', i):
            i = src.find('*/', i) + 2
            continue
        if c == "'":  # char literal
            j = i + 1
            while j < n and src[j] != "'":
                j += 2 if src[j] == '\\' else 1
            i = j + 1
            continue
        m = re.match(r'(\$*)(@?)("+)', src[i:i + 8]) if c in '$@"' else None
        if m:
            dollars, verbatim, quotes = m.group(1), m.group(2), m.group(3)
            start = i
            j = i + len(dollars) + len(verbatim)
            if len(quotes) >= 3 and not verbatim:  # raw string
                q = '"' * len(quotes)
                k = src.find(q, j + len(q))
                body = src[j + len(q):k]
                if '\n' in body:  # multi-line raw: drop the first and last line, remove the indentation of the last
                    lines = body.split('\n')
                    indent = len(lines[-1]) - len(lines[-1].lstrip())
                    body = '\n'.join(l[indent:] for l in lines[1:-1]).replace('\r', '')
                yield start, k + len(q), body, bool(dollars)
                i = k + len(q)
                continue
            if len(quotes) == 2 and not verbatim:  # "" empty string
                yield start, j + 2, '', bool(dollars)
                i = j + 2
                continue
            j += 1
            buf = []
            while j < n:
                ch = src[j]
                if verbatim:
                    if ch == '"':
                        if j + 1 < n and src[j + 1] == '"':
                            buf.append('"'); j += 2; continue
                        break
                    buf.append(ch); j += 1; continue
                if ch == '\\':
                    e = src[j + 1]
                    if e == 'u':
                        buf.append(chr(int(src[j + 2:j + 6], 16))); j += 6; continue
                    if e == 'x':
                        h = re.match(r'[0-9a-fA-F]{1,4}', src[j + 2:]).group(0)
                        buf.append(chr(int(h, 16))); j += 2 + len(h); continue
                    buf.append(ESC.get(e, e)); j += 2; continue
                if ch == '"':
                    break
                buf.append(ch); j += 1
            yield start, j + 1, ''.join(buf), bool(dollars)
            i = j + 1
            continue
        i += 1


def joined(src):
    """Literals, with those joined by '+' (and only whitespace) read as one; a chain with an interpolated piece is left out."""
    group, end, poisoned = '', -1, False
    for start, stop, value, interpolated in literals(src):
        if end >= 0 and re.fullmatch(r'\s*\+\s*', src[end:start]):
            poisoned = poisoned or interpolated
            group += value
            end = stop
            continue
        if end >= 0 and not poisoned:
            yield group
        group, end, poisoned = value, stop, interpolated
    if end >= 0 and not poisoned:
        yield group


def looks_like_html(s):
    return len(s) >= 4 and re.search(r'<[a-zA-Z!/?]', s) is not None


pages = {}
tests = os.path.join(fhp, 'tests', 'z3l.FastHtmlParser.Tests')
for suite, files in SUITES.items():
    for f in files:
        src = open(os.path.join(tests, f), encoding='utf-8-sig').read()
        for value in joined(src):
            if suite == 'jsonld' and not looks_like_html(value) and value.lstrip()[:1] in ('{', '['):
                value = '<html><head><title>JSON-LD</title><script type="application/ld+json">' + value + '</script></head><body><p>x</p></body></html>'
            # "\uD83D\uDE00" escapes are one character; a lone surrogate cannot be written as UTF-8: left out
            value = value.encode('utf-16', 'surrogatepass').decode('utf-16', 'replace')
            if '\ufffd' in value and '\ufffd' not in src or not looks_like_html(value) or len(value) > 200_000:
                continue
            pages.setdefault((suite, value), None)

# pages written here: every kind of form control, and JSON-LD as sites write it
EXTRA = [
    ('forms', '<form id="f1" action="search.aspx?x=1" method="POST" enctype="multipart/form-data">'
              '<input type="hidden" name="__VIEWSTATE" value="/wEPDw==&amp;"><input name="q" value=" phone ">'
              '<input type="checkbox" name="c" checked><input type="radio" name="r" value="a"><input type="radio" name="r" value="b" checked>'
              '<select name="s"><option value="1">one<option selected>two</select><textarea name="t">\r\nline</textarea>'
              '<input type="submit" name="go" value="Go"><button name="b" value="bv">B</button><button type="button" name="nb">N</button>'
              '<input type="image" name="img" src="i.png"><input name="dis" value="x" disabled></form>'
              '<input name="outside" value="o" form="f1"><form action="" method="get"><input name="only" value="1"></form>'
              '<form method="dialog" enctype="text/plain"><input name="z" value="2"><input type="submit"></form>'),
    ('jsonld', '<html><head><script type="application/ld+json; charset=utf-8">{"@context":"https://schema.org","@graph":['
               '{"@type":"Product","@id":"#p","name":"Phone &amp; case","image":[{"@id":"#img"},"/b.jpg"],"offers":{"@id":"#o"},'
               '"brand":{"@type":"Brand","name":"X"}},{"@type":"Offer","@id":"#o","price":"1 990,50","priceCurrency":"RUB",'
               '"availability":"http://schema.org/InStock"},{"@type":"ImageObject","@id":"#img","url":"a.jpg"}]}</script>'
               '<script type="application/ld+json">\n<!--\n{"@type":"NewsArticle","headline":"Line\nbreak","author":[{"@type":"Person","name":"A"},"B"],'
               '"datePublished":"2026-12-18"};\n-->\n</script><script type="application/ld+json">{"@type":"Thing" "broken":1}</script>'
               '<script type="APPLICATION/LD+JSON">[{"@type":["schema:Recipe","http://example.org/X"],"recipeYield":4},{"@context":"x"}]</script>'
               '</head><body><p>x</p></body></html>'),
]
for suite, value in EXTRA:
    pages.setdefault((suite, value), None)

counts = {}
for (suite, value) in pages:
    counts[suite] = counts.get(suite, 0) + 1
    name = 'features-%s-%03d.html' % (suite, counts[suite])
    with open(os.path.join(out, name), 'w', encoding='utf-8', newline='') as fh:
        fh.write(value)
print(len(pages), 'pages:', ', '.join('%s %d' % kv for kv in counts.items()))
