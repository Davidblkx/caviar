# Lookup category (`finance_lookup_category`)

Matches a provider or merchant string against your configured **Provider Mappings** in Finance (exact match first, then longest `contains` match, case-insensitive).

Use this node when you want to **branch** on whether a merchant is already known—for example, automatically accepting known providers while routing unknown ones to an LLM or `await_input`.

## Inputs

| Name | Type | Required | Default | Description |
|---|---|---|---|---|
| `provider` | `string` | Yes | — | Provider or merchant text to look up (e.g. `"CONTINENTE MODELO LISBOA"`). |

## Branches & Outputs

| Branch | Label | When taken | Output |
|---|---|---|---|
| `matched` | Matched | A provider mapping matched | `{ "category_id": "<uuid>", "category_name": "Groceries", "provider_pattern": "continente", "match_mode": "contains" }` |
| `unmatched` | Unmatched | No provider mapping matched | `{ "provider": "<input text>" }` |

## Examples

### 1. Auto-categorize known merchants, ask an LLM for unknown ones

```json
{
  "provider": "{{extract.parsed.provider}}"
}
```

- Wire `matched` → `finance_create_invoice` using `category_id: "{{$category_id}}"`.
- Wire `unmatched` → `openrouter` (or `await_input`) to classify the unknown merchant first, then create the invoice.

### 2. Check a bank statement description before importing

```json
{
  "provider": "{{$input.item.Description}}"
}
```

## Tips

- Note that `finance_create_invoice` and `finance_create_ledger_row` **already run this lookup automatically** when `category_id` is omitted. You only need `finance_lookup_category` explicitly when you want custom fallback behavior on `unmatched`.
- Manage your provider rules in **Finance → Categories & Mappings**.
