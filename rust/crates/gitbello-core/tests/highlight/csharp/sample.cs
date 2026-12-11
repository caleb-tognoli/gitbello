using System;
using System.Collections.Generic;
using static System.Math;
using Json = System.Text.Json;

#nullable enable
namespace Store.Orders.Checkout;

/// <summary>A bag of items.</summary>
[Serializable]
public sealed record Item(string Name, int Count);

public class Bag<T> : IEnumerable<T> where T : notnull
{
    private readonly List<T> _items = new();
    public const int MaxItems = 64;

    public async Task<bool> AddAsync(T item, CancellationToken token = default)
    {
        if (_items.Count >= MaxItems) throw new InvalidOperationException("full");
        _items.Add(item);
        var label = $"Added {item} ({_items.Count:D2} of {{max}})";
        var path = @"C:\no\escapes ""quoted""";
        var both = $@"{path}\{label}";
        using Stream s = File.OpenRead(path);
        char c = 'x'; decimal price = 9.99m; long big = 0xFF_FFL;
        foreach (var x in _items) Console.WriteLine(x?.ToString() ?? "null");
        return await Task.FromResult(true); /* block */
    }

    [HttpGet("{id}")] [Authorize(Roles = "Admin")]
    public void Load(int[] keys, [FromBody] Dto dto, [FromQuery(Name = "q")] string q)
    {
        cmd.CommandText = $"""
            SELECT DISTINCT ON (k) k, "TesseraID"
            FROM (SELECT {Key} AS k, * FROM t WHERE {Key} = ANY($1)) p
            """;
        cmd.Parameters.Add(Keys(keys));
        var json = $$"""{"id": {{id}}, "name": "{{Name}}"}""";
        var quoted = """"He said """hi"""."""";
        int[] ys = [One, Two];
        var first = keys switch { [First] => 1, _ => keys[0] };
    }

    [return: NotNull]
    [Range(1, 100), Column(TypeName = "decimal(18,2)")] // comment
    [JsonConverter(typeof(Converter))]
    public string Name { get; init; }

    [Validator<int>]
    [Range<decimal>(1, 10), Obsolete]
    [Foo<List<string>>(Name = "a")] public void M() { }

    [Route("api/items/{id}",
        Name = "items", Order = 2), Authorize(Roles =
        "Admin")
    ]
    public string Report(Item[] items) => $"""
        total: {Sum(items,
            x => x.Price)} of {items.Length}
        """;
}

class Box<T> : Base, IBox<T> where T : IItem
{
    void Reset() { Count = MaxItems; Items.Clear(); }
    T? Find(Item[] all) => (T)Get<Item>(all) ?? default(T);
    void M(object o) { if (o is Box<T> b && Ready) return; var c = Color.Red; }
}
