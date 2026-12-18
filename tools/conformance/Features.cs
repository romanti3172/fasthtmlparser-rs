// The features built on the parser, for the ports to match: attributes, forms, Markdown, Sanitize, JSON-LD, Article.
//   dotnet run -c Release -- features <input dir> <expected dir>
//     <expected>/<page>.json for every page of <input dir> (see Write below for the fields);
//   dotnet run -c Release -- articles <Mozilla readability test-pages dir> <expected dir>
//     <expected>/<page>.json: Article() and IsProbablyReadable() of each test page of Mozilla Readability
//     (github.com/mozilla/readability, test/test-pages, Apache License 2.0: the pages are not copied, only the results).
//
// Positions are UTF-8 byte offsets, as in the tag dump; tags are named by their index in document order.
// Strings are written as they are: a port must give the same text, byte for byte, unless the field says otherwise.
using System.Globalization;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;
using z3l.FastHtmlParser;

static class Features
{
    // the page URL, as for the tag dump: links are resolved against it
    const string PageUrl = "https://Example.com:443/catalog/page-1.html?sort=asc#top";
    const string ArticleUrl = "http://fakehost/test/page.html";

    static readonly JsonSerializerOptions Json = new()
    {
        WriteIndented = false,
        Encoder = System.Text.Encodings.Web.JavaScriptEncoder.UnsafeRelaxedJsonEscaping,
    };

    /// <summary>Two option sets besides the default one, so that every switch of SanitizeOptions is used.</summary>
    static SanitizeOptions SanitizeA()
    {
        var options = new SanitizeOptions { LinkRel = "nofollow noopener" };
        options.AllowedAttributes.Remove("style");
        options.AllowedTags.Add("iframe");
        options.RemovedWithContent.Remove("iframe");
        options.AllowedSchemes.Add("ftp");
        options.AllowedCssProperties.Remove("color");
        return options;
    }

    static SanitizeOptions SanitizeB() => new() { AllowDataAttributes = true, AllowDataImages = true, AbsoluteUrls = false };

    public static void Dump(string input, string output)
    {
        Directory.CreateDirectory(output);
        var utf8 = new UTF8Encoding(false);
        int pages = 0;
        foreach (var file in Directory.GetFiles(input, "*.html").Order(StringComparer.Ordinal))
        {
            var source = File.ReadAllText(file, utf8);
            var result = Page(source);
            File.WriteAllText(Path.Combine(output, Path.GetFileNameWithoutExtension(file) + ".json"), result.ToJsonString(Json), utf8);
            pages++;
        }
        Console.WriteLine($"features: {pages} pages");
    }

    public static void DumpArticles(string testPages, string output)
    {
        Directory.CreateDirectory(output);
        var utf8 = new UTF8Encoding(false);
        int pages = 0;
        foreach (var dir in Directory.GetDirectories(testPages).Order(StringComparer.Ordinal))
        {
            var file = Path.Combine(dir, "source.html");
            if (!File.Exists(file)) continue;
            var source = File.ReadAllText(file, utf8);
            using var doc = new HtmlParser(source, ArticleUrl);
            var result = new JsonObject
            {
                ["probablyReadable"] = doc.IsProbablyReadable(),
                ["article"] = Article(doc.Article()),
            };
            File.WriteAllText(Path.Combine(output, Path.GetFileName(dir) + ".json"), result.ToJsonString(Json), utf8);
            pages++;
        }
        Console.WriteLine($"articles: {pages} pages");
    }

    static JsonObject Page(string source)
    {
        using var doc = new HtmlParser(source, PageUrl);
        var bytes = ByteOffsets(source);
        var tags = doc.ToList();
        var index = new Dictionary<ParserTag, int>(ReferenceEqualityComparer.Instance);
        for (int i = 0; i < tags.Count; i++) index[tags[i]] = i;
        int Index(ParserTag t) => index[t];

        // attributes: [tag index, [[name, value, body, hasValue], ...]] for every tag that has any
        var attributes = new JsonArray();
        for (int i = 0; i < tags.Count; i++)
        {
            var list = tags[i].Attributes();
            if (list.Count == 0) continue;
            var row = new JsonArray();
            foreach (var a in list) row.Add(new JsonArray(a.Name, a.Value, a.Body, a.HasValue));
            attributes.Add(new JsonArray(i, row));
        }

        // forms: every form of the page with its controls and fields; the form of each tag that has one
        var forms = new JsonArray();
        foreach (var form in doc.Forms())
        {
            var controls = form.Controls();
            var bySubmitter = new JsonArray();
            foreach (var c in controls)
            {
                // the fields as sent by each control, whether it can submit or not (it is then ignored)
                bySubmitter.Add(new JsonArray(Index(c), Fields(form.Fields(c))));
            }
            forms.Add(new JsonObject
            {
                ["tag"] = Index(form.Tag),
                ["action"] = form.Action,
                ["method"] = form.Method,
                ["enctype"] = form.Enctype,
                ["controls"] = new JsonArray(controls.Select(c => (JsonNode)Index(c)).ToArray()),
                ["fields"] = Fields(form.Fields()),
                ["fieldsBySubmitter"] = bySubmitter,
            });
        }
        var formOf = new JsonArray();
        for (int i = 0; i < tags.Count; i++)
        {
            if (tags[i].Form() is { } f) formOf.Add(new JsonArray(i, Index(f.Tag)));
        }

        // the parts a port is asked for besides the whole page: the first few blocks of each kind
        var scopes = doc.Css("article, main, table, ul, ol, blockquote, pre, dl, form, p").Take(6).ToList();

        var noLinks = new MarkdownOptions { Links = false, Images = false };
        var markdown = new JsonObject
        {
            ["page"] = doc.Markdown(),
            ["pageNoLinksNoImages"] = doc.Markdown(noLinks),
            ["pageLinksOnly"] = doc.Markdown(new MarkdownOptions { Images = false }),
            ["text"] = HtmlText.ToMarkdown(source),     // no page URL: links stay as written
            ["scopes"] = new JsonArray(scopes.Select(t => (JsonNode)new JsonArray(Index(t), t.Markdown(), t.Markdown(noLinks))).ToArray()),
        };

        var sanitize = new JsonObject
        {
            ["page"] = doc.Sanitize(),
            ["pageA"] = doc.Sanitize(SanitizeA()),
            ["pageB"] = doc.Sanitize(SanitizeB()),
            ["text"] = HtmlText.Sanitize(source),       // no page URL
            ["scopes"] = new JsonArray(scopes.Select(t => (JsonNode)new JsonArray(Index(t), t.Sanitize())).ToArray()),
        };

        return new JsonObject
        {
            ["attributes"] = attributes,
            ["forms"] = forms,
            ["formOf"] = formOf,
            ["markdown"] = markdown,
            ["sanitize"] = sanitize,
            ["jsonLd"] = JsonLd(doc.JsonLd(), bytes),
            ["probablyReadable"] = doc.IsProbablyReadable(),
            ["article"] = Article(doc.Article()),
        };
    }

    static JsonArray Fields(IReadOnlyList<KeyValuePair<string, string>> fields) =>
        new(fields.Select(f => (JsonNode)new JsonArray(f.Key, f.Value)).ToArray());

    /// <summary>
    /// JSON-LD: the items with their values (compare as JSON, not as text: the order of the properties is kept, numbers
    /// are written as in the page) and what each getter gives for each property of the item; the positions of the
    /// blocks that could not be read (the messages are not compared: they come from the JSON reader of each language).
    /// </summary>
    static JsonObject JsonLd(StructuredData data, int[] bytes)
    {
        var items = new JsonArray();
        foreach (var item in data.Items)
        {
            var getters = new JsonObject();
            foreach (var property in item.Value.EnumerateObject())
            {
                var name = property.Name;
                if (getters.ContainsKey(name)) continue; // a repeated property: the getters read the last one
                getters[name] = new JsonObject
                {
                    ["string"] = item.GetString(name),
                    ["strings"] = new JsonArray(item.GetStrings(name).Select(s => (JsonNode)s).ToArray()),
                    ["decimal"] = item.GetDecimal(name)?.ToString(CultureInfo.InvariantCulture),
                    ["url"] = item.GetUrl(name),
                    ["urls"] = new JsonArray(item.GetUrls(name).Select(s => (JsonNode)s).ToArray()),
                    ["items"] = new JsonArray(item.GetItems(name).Select(i => (JsonNode)Short(i)).ToArray()),
                };
            }
            items.Add(new JsonObject
            {
                ["types"] = new JsonArray(item.Types.Select(t => (JsonNode)t).ToArray()),
                ["id"] = item.Id,
                ["position"] = bytes[item.Position],
                ["value"] = Node(item.Value),
                ["getters"] = getters,
            });
        }

        // Find / FindAll / FindById for every type and id on the page, also in the nested items
        var find = new JsonObject();
        var types = new SortedSet<string>(StringComparer.Ordinal);
        var ids = new SortedSet<string>(StringComparer.Ordinal);
        foreach (var item in data.Items) Collect(item.Value, types, ids, 0);
        foreach (var type in types)
        {
            find[type] = new JsonArray(data.FindAll(type).Select(i => (JsonNode)Short(i)).ToArray());
        }
        var findById = new JsonObject();
        foreach (var id in ids)
        {
            findById[id] = data.FindById(id) is { } found ? Short(found) : null;
        }

        return new JsonObject
        {
            ["items"] = items,
            ["errors"] = new JsonArray(data.Errors.Select(e => (JsonNode)bytes[e.Position]).ToArray()),
            ["findAll"] = find,
            ["findById"] = findById,
        };
    }

    /// <summary>The value written anew: no comments or trailing commas of the page, numbers as written.</summary>
    static JsonNode? Node(JsonElement value) => JsonSerializer.SerializeToNode(value);

    static JsonObject Short(StructuredItem item) => new()
    {
        ["types"] = new JsonArray(item.Types.Select(t => (JsonNode)t).ToArray()),
        ["id"] = item.Id,
        ["value"] = Node(item.Value),
    };

    static void Collect(JsonElement value, SortedSet<string> types, SortedSet<string> ids, int depth)
    {
        if (depth > 64) return;
        if (value.ValueKind == JsonValueKind.Array)
        {
            foreach (var v in value.EnumerateArray()) Collect(v, types, ids, depth + 1);
            return;
        }
        if (value.ValueKind != JsonValueKind.Object) return;
        foreach (var p in value.EnumerateObject())
        {
            if (p.Name == "@type")
            {
                if (p.Value.ValueKind == JsonValueKind.String) types.Add(p.Value.GetString()!);
                else if (p.Value.ValueKind == JsonValueKind.Array)
                {
                    foreach (var t in p.Value.EnumerateArray())
                    {
                        if (t.ValueKind == JsonValueKind.String) types.Add(t.GetString()!);
                    }
                }
            }
            else if (p.Name == "@id" && p.Value.ValueKind == JsonValueKind.String) ids.Add(p.Value.GetString()!);
            else Collect(p.Value, types, ids, depth + 1);
        }
    }

    static JsonNode? Article(ReadableArticle? article) => article == null ? null : new JsonObject
    {
        ["title"] = article.Title,
        ["byline"] = article.Byline,
        ["excerpt"] = article.Excerpt,
        ["siteName"] = article.SiteName,
        ["publishedTime"] = article.PublishedTime,
        ["image"] = article.Image,
        ["language"] = article.Language,
        ["content"] = article.Content,
        ["textContent"] = article.TextContent.Replace(Environment.NewLine, "\n"),
        // Markdown is not written: it is the Markdown of Content with the page URL, which the Markdown data covers
        // in UTF-16 code units, as .NET counts: a port that counts otherwise compares the text instead
        ["length"] = article.Length,
    };

    static int[] ByteOffsets(string source)
    {
        var bytes = new int[source.Length + 1];
        for (int i = 0; i < source.Length; i++)
        {
            bytes[i + 1] = bytes[i] + (char.IsHighSurrogate(source[i]) ? 4 : char.IsLowSurrogate(source[i]) ? 0 : Encoding.UTF8.GetByteCount(source.AsSpan(i, 1)));
        }
        return bytes;
    }
}
