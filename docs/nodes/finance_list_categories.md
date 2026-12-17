# List categories (`finance_list_categories`)

Lists your finance categories, together with the shapes classification nodes need: `names` (the options to choose from) and `by_name` (to turn the chosen name back into a category id).

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `search` | `string` | No | — | Only categories whose name contains this text (case-insensitive). |

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `ok` | Categories | One or more categories | `{ "categories": [{ "id": "<uuid>", "name": "Groceries", "color": null, "icon": null, "created_at": "..." }], "names": ["Groceries"], "by_name": { "Groceries": "<uuid>" }, "count": 1 }` |
| `empty` | None | No categories found | Same shape, with empty values and `count: 0` |

## Example

### Let an LLM choose the category of an invoice

With this node's id set to `cats`, followed by a `gemini` node `classify` with `expect_json: true`:

```json
{
  "prompt": "Reply with JSON { \"choice\": <one of the names> }.\nNames: {{cats.names}}\nProvider: {{$input.provider}}",
  "expect_json": true
}
```

Then, in `finance_create_invoice`:

```json
{
  "provider": "{{$input.provider}}",
  "category_id": "{{get(cats.by_name, classify.parsed.choice)}}"
}
```

## Tips

- `get()` returns `null` for a name that is not in the map, so an unexpected answer leaves `category_id` unset instead of failing.
- To match a provider against your saved rules, use [`finance_lookup_category`](finance_lookup_category.md).
