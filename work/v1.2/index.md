# Caviar v1.2 Implementation Plan

This folder contains the self-contained implementation tasks derived from [next_release.md](../next_release.md). Each task file is designed to be handed directly to an implementation agent with all relevant file paths, architecture decisions, migration numbers, and verification steps included.

## Architectural Decisions Locked In

- **Complex Types**: Global registry stored in SQLite (`custom_types`), reusable across all workflows, supporting primitives (`string`, `integer`, `number`, `boolean`), `enum`, `array<T>`, and nested structs (with cycle prevention).
- **Array Iteration**: Two complementary mechanisms:
  1. Pure inline array helpers (`map`, `filter`, `pluck`, `find`, `first`, `last`, `join`, `flatten`, `unique`, `sum`) in `caviar-core::expr`.
  2. Durable sub-workflow `for_each` node that spawns child jobs per array element, pauses the parent in `waiting_children`, and resumes with ordered collected results.
- **Gemini Node**: Uses Gemini REST API (`generateContent` with `x-goog-api-key` header) for text prompts + Structured Outputs (`responseMimeType: "application/json"` + `responseJsonSchema` compiled from a Complex Type). Multimodal file attachments are deferred to a future release.
- **Invoice Status Lifecycle**: Adds `undefined` as the new default status on creation. Linking a ledger statement marks invoices `paid` (or `partially_paid` if partial). Unlinking back to zero paid reverts to `undefined`. `unpaid` (displayed as **"Not Paid"**) is only set manually. `overdue` derivation applies only to `unpaid` invoices past due date (not `undefined`).

## SQLite Migration Allocation

To avoid migration numbering conflicts across parallel work, migrations are pre-allocated:

| Migration | Task | Summary |
|---|---|---|
| `0005_invoice_undefined_status.sql` | Task 03 | Add `'undefined'` to `invoices.status` CHECK constraint |
| `0006_custom_types.sql` | Task 04 | Create `custom_types` table and add `workflows.input_type_id` |
| `0007_for_each_child_jobs.sql` | Task 08 | Add `parent_job_id`, `parent_node_id`, `item_index` and `'waiting_children'` status |

## Task Execution Order & Dependencies

| # | Task File | Depends On | Area | Done |
|---|---|---|---|
| 01 | [01-bugfixes-cents-and-action-overflow.md](./01-bugfixes-cents-and-action-overflow.md) | — | Bugfixes (`to_cents`, Action Needed overflow) | ✅ |
| 02 | [02-llm-json-fallback-and-failed-output.md](./02-llm-json-fallback-and-failed-output.md) | — | LLM JSON extraction fallback & failed step output UI | ✅ |
| 03 | [03-invoice-undefined-status.md](./03-invoice-undefined-status.md) | — | Finance invoice status lifecycle (`undefined` / `Not Paid`) | ✅ |
| 04 | [04-complex-types-backend-and-api.md](./04-complex-types-backend-and-api.md) | — | Global Complex Types storage, JSON Schema compiler & REST API | ✅ |
| 05 | [05-complex-types-ui-and-studio-integration.md](./05-complex-types-ui-and-studio-integration.md) | 04 | Types CRUD UI, typed Manual Run form, Transform/AwaitInput & Variable Picker hints | ✅ |
| 06 | [06-gemini-node.md](./06-gemini-node.md) | 02, 04 | Gemini REST API node with Structured Output & Settings config | ✅ |
| 07 | [07-expression-array-helpers.md](./07-expression-array-helpers.md) | — | Inline array helper functions in expression engine | ✅ |
| 08 | [08-foreach-subjobs-engine-and-node.md](./08-foreach-subjobs-engine-and-node.md) | — | Durable parent/child sub-jobs engine & `for_each` node | ✅ |
| 09 | [09-foreach-studio-and-jobs-ui.md](./09-foreach-studio-and-jobs-ui.md) | 08 | Studio workflow picker for `for_each` & parent/child Jobs UI | ✅ |

## Standard Verification Checklist (Every Task)

Every task must pass before being considered complete:

```bash
# Backend checks (Rust Edition 2024, unsafe_code = "forbid")
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Whenever API DTOs or routes change:
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
cd web && npm run gen:api

# Frontend build check (whenever web/ files change):
cd web && npm run build
```
