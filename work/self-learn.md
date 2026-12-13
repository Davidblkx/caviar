# Self-Learn: LLM-to-Rule Distillation for Email & Document Parsing

## Motivation

Most incoming emails (invoices, bills, delivery packages) come from the same recurring providers and follow machine-generated templates (~90% of volume). Running an AI node on every email burns tokens redundantly.

Since Caviar already persists historical runs (`job_history`: `input_json`, `results_json`, `trace_json`), we have a labeled dataset of `(input -> AI_output)` pairs that an agent can distill into deterministic, zero-token extraction rules.

## Existing Building Blocks in Caviar

- **Historical run dataset**: `crates/caviar-storage/src/jobs.rs` (`job_history` stores full inputs, node results, and traces).
- **Deterministic expression engine**: `crates/caviar-core/src/expr.rs` already supports `regex_extract`, `to_cents`, `contains`, `starts_with`, `ends_with`, `lower`, `upper`, `trim`, `??`, etc.
- **Flow primitives**: `switch`, `transform` (`eval_expressions`), and `await_validation` in `crates/caviar-nodes/src/flow.rs` and `human.rs`.

## Core Architecture: Fast-Path + AI Fallback

Instead of generating a separate full workflow per provider (which fragments triggers and downstream domain logic), place a **deterministic fast-path** in front of the AI node with **automatic fallback**:

```text
Email arrives
  └─▶ Match learned rule? (sender + subject + deterministic extractors)
        ├─ Yes & all required fields extracted ─▶ Done ($0 tokens)
        └─ No / missing required field         ─▶ Fallback to AI node
```

Benefits:
- **Single downstream flow**: Creating invoices, packages, and notifications stays centralized.
- **Resilience to template drift**: If a provider redesigns their email template and a regex fails to match a required field, the run transparently falls back to the AI node instead of failing or saving bad data.
- **Drift detection**: Consecutive fallbacks on a previously matching rule can automatically flag the rule as drifted / ready to re-learn.

## Closed-Loop Rule Synthesis (Generate → Replay → Verify)

With ~10 historical runs for a provider, the agent's output can be verified deterministically before activation:

1. **Cluster runs**: Group completed runs by `(sender_domain, extracted_kind)` (e.g., `amazon.es` + `delivery_shipped`), not just sender — a single provider often sends multiple template types (order confirmed, shipped, delivered, invoice, refund).
2. **Train / holdout split**: Feed ~7 `(input, ai_output)` pairs to the agent and hold out ~3 runs as a test set.
3. **Generate**: Prompt the agent to produce a matcher condition and field extraction expressions using Caviar's `expr.rs` syntax.
4. **Replay & verify locally**: Evaluate the generated expressions in Rust against all 10 runs (zero tokens). Require 100% match on the holdout set; if a test case fails, feed the diff back to the agent for a retry.
5. **Human approval**: Present the rule and its replay accuracy in the dashboard (or via `await_validation`) for one-click activation.

## Edge Cases & Prerequisites

- **HTML normalization**: Stripping HTML / collapsing whitespace before matching makes generated regexes far less brittle.
- **Date & locale parsing**: Amounts are covered by `to_cents`, but localized dates (e.g. `12 de março de 2026`, `DD/MM/YYYY` vs `MM/DD/YYYY`) are fragile in raw regex. Adding a `parse_date` helper to `crates/caviar-core/src/expr.rs` would simplify generated rules.
- **Label quality**: Prefer runs that passed human validation (or had no subsequent manual edits) as training examples so past AI mistakes aren't codified into rules.
- **Template drift lifecycle**: Track hit count, fallback count, and last-matched timestamp per rule so stale/broken rules can be paused and re-learned automatically.

## Implementation Options

### Option A — Lightweight (Workflow-Level)
- Add a "Learn from runs" action that takes selected `job_history` runs, synthesizes a `switch` branch + `transform` node (or provider sub-workflow), verifies it against those runs, and lets the user insert it ahead of the AI node.
- Fastest to prototype; no new runtime node or rule table required.

### Option B — First-Class (`learned_extract` / Rule Table)
- Store learned rules in SQLite (matcher expression, field extractor map, required fields, stats/drift counters, status: `draft` / `active` / `drifted`).
- Provide a node (or wrapper mode on AI extraction) that tries active rules first and falls back to Gemini/OpenRouter.
- Automatically detect when an unmatched `(sender_domain, kind)` reaches a threshold (e.g. 5–10 AI runs) and surface a dashboard suggestion: *"10 runs from `edp.pt` (invoice) — distill into free rule?"*
- Cleaner long-term UX and true self-learning loop.
