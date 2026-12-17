# Task 06: Invokable Workflows (`invoke_workflow` Node)

## Dependencies
None.

## Goal
Add a new Flow node **`invoke_workflow`** that invokes another workflow once with a provided input value, waits durably for its sub-job to complete, and exposes its output as `{ output, job_id }` on the `ok` branch:
1. Reuses Caviar's existing durable child-job infrastructure (`TriggerKind::SubJob`, `JobStatus::WaitingChildren`, `ChildLink`, `GET /jobs/{id}/children`, `SubJobsPanel`, debug child cleanup, and run exports) with **no database migration**.
2. Enforces the same safety guards as `for_each` via `validate_spawn_target`:
   - Rejects unknown or invalid target workflows.
   - Prevents cycles (`workflow_id == job.workflow_id || job.ancestor_workflow_ids.contains(&workflow_id)`).
   - Enforces max nesting depth via `engine.max_event_depth` (default 5, configurable in Settings → Engine).
3. Wired cleanly into Studio's `NodeInspector.tsx` using the existing `SubWorkflowPicker` (with target workflow input-type hint and "Open sub-workflow ↗" link).

---

## Part 1: `InvokeWorkflow` Node (`crates/caviar-nodes/src/flow.rs` & `lib.rs`)

Add `pub struct InvokeWorkflow;` in `crates/caviar-nodes/src/flow.rs` right after `ForEach`:

### Node Definition
- `key()`: `"invoke_workflow"`
- `name()`: `"Invoke workflow"`
- `category()`: `NodeCategory::Flow`
- `description()`: `"Runs another workflow as a durable sub-job with the given input, waits for it to finish, and returns its output."`
- `inputs()`:
  1. `NodeField::required("workflow_id", T::String, "Sub-workflow to invoke (its id)")`
  2. `NodeField::optional("input", T::Any, "Value passed as $input to the sub-workflow (defaults to {})")`
- `branches(&self, _)`:
  - Single branch `NodeBranch::new("ok", "Done", "Sub-workflow completed")`:
    - `out("output", T::Any, "Output value returned by the sub-workflow")`
    - `out("job_id", T::String, "ID of the sub-job that ran")`
- `run(&self, _ctx: &NodeContext, input: RRValue) -> NodeOutcome`:
  1. Parse `let workflow_id = try_node!(req_uuid(&input, "workflow_id"));`.
  2. Extract child input:
     ```rust
     let child_input = match opt(&input, "input") {
         None | Some(RRValue::None) => RRValue::empty_map(),
         Some(v) => v.clone(),
     };
     ```
  3. Return:
     ```rust
     NodeOutcome::SpawnChildren {
         workflow_id,
         items: vec![child_input],
         on_item_error: ChildErrorPolicy::FailFast,
     }
     ```

### Node Registration (`crates/caviar-nodes/src/lib.rs`)
In `register_flow_and_human_nodes(registry: &mut NodeRegistry)`:
- Add `registry.register(Arc::new(flow::InvokeWorkflow))?;` right after `flow::ForEach`.
- Update the doc comment on `register_flow_and_human_nodes`.

---

## Part 2: Engine Single-Child Collection (`crates/caviar-core/src/engine.rs`)

Update `execute_single_step` and `collect_children` in `crates/caviar-core/src/engine.rs`:

1. Pass `step: &WorkflowNode` into `self.collect_children(&job, step, batch_id).await?`.
2. Inside `collect_children`:
   - Keep the existing `BEGIN IMMEDIATE` transaction check: if any child in `children` is `ChildState::Active`, re-park in `WaitingChildren` and return `Ok(None)`.
   - After dropping `tx`, branch on `step.node_key.as_str() == "invoke_workflow"`:
     ```rust
     if step.node_key == "invoke_workflow" {
         let Some(child) = children.into_iter().next() else {
             return Ok(Some(NodeOutcome::fail(
                 "sub-workflow child job is missing",
             )));
         };
         let job_id = child.id.to_string();
         return Ok(Some(match child.state {
             ChildState::Completed(output_json) => {
                 let output = serde_json::from_str(&output_json).unwrap_or(RRValue::None);
                 let mut value = RRValue::empty_map();
                 if let Some(m) = value.as_map_mut() {
                     m.insert("output".into(), output);
                     m.insert("job_id".into(), RRValue::from(job_id.as_str()));
                 }
                 NodeOutcome::next("ok", value)
             }
             ChildState::Failed(error) => {
                 let mut partial = RRValue::empty_map();
                 if let Some(m) = partial.as_map_mut() {
                     m.insert("output".into(), RRValue::None);
                     m.insert("job_id".into(), RRValue::from(job_id.as_str()));
                     m.insert("error".into(), RRValue::from(error.as_str()));
                 }
                 NodeOutcome::fail(format!("sub-workflow failed: {error}")).with_output(partial)
             }
             ChildState::Cancelled(error) => {
                 let mut partial = RRValue::empty_map();
                 if let Some(m) = partial.as_map_mut() {
                     m.insert("output".into(), RRValue::None);
                     m.insert("job_id".into(), RRValue::from(job_id.as_str()));
                     m.insert("error".into(), RRValue::from(error.as_str()));
                 }
                 NodeOutcome::fail(format!("sub-workflow cancelled: {error}")).with_output(partial)
             }
             ChildState::Active => unreachable!("checked above"),
         }));
     }
     ```
   - Notice: because `NodeOutcome::fail(...)` is returned when the sub-workflow fails or is cancelled, `execute_single_step` routes to `on_error` if wired (with `{ output: null, job_id, error }` available on `$error` / trace) or fails the parent job otherwise — matching every other node in Caviar!
   - Also check `validate_spawn_target`: it already enforces:
     - Target exists and is valid (`validate_workflow`).
     - Not a cycle (`workflow_id == job.workflow_id || job.ancestor_workflow_ids.contains(&workflow_id)`).
     - Depth guard (`job.event_depth.saturating_add(1) > max_depth` using `engine.max_event_depth`).

---

## Part 3: Studio Inspector & Sub-Job UI Labels

1. **`web/src/features/workflows/components/NodeInspector.tsx`**:
   - Reuse `SubWorkflowPicker` for `invoke_workflow` just like `for_each`:
     ```tsx
     ) : (entry.key === "for_each" || entry.key === "invoke_workflow") && field.name === "workflow_id" ? (
       <StructuredOrRaw
         key={`${node.id}:workflow_id`}
         field={field}
         value={node.data.input.workflow_id}
         onChange={(v) => setInput("workflow_id", v)}
         scope={scope}
         hint={entry.key === "for_each" ? "run once per element" : "workflow to run"}
       >
         <SubWorkflowPicker
           value={typeof node.data.input.workflow_id === "string" ? node.data.input.workflow_id : ""}
           currentId={workflowId}
           typeNames={typesById}
           onChange={(id) => setInput("workflow_id", id || undefined)}
         />
       </StructuredOrRaw>
     ```
   - Optional polish in `SubWorkflowPicker` (or right under `input` when `entry.key === "invoke_workflow"`): if the selected target workflow has an `input_type_id` present in `typesById`, show a subtle 1-line hint of its expected input type name (e.g., `Expects input type: InvoicePayload`).
2. **`web/src/features/jobs/SubJobBadge.tsx`**:
   - Broaden the tooltip text from `"Sub-job started by a for_each step"` to `"Sub-job started by a parent workflow"`.
3. **Documentation (`docs/nodes/invoke_workflow.md` & `docs/nodes/README.md`)**:
   - Add `docs/nodes/invoke_workflow.md` following the exact format of `docs/nodes/for_each.md`, documenting inputs (`workflow_id`, `input`), output (`{ output, job_id }`), `on_error`, cycle protection, and `engine.max_event_depth`.
   - Add `invoke_workflow` to the Flow table in `docs/nodes/README.md`.

---

## Tests to Write

In `crates/caviar-nodes/tests/for_each.rs` (or a new sibling test file `crates/caviar-nodes/tests/invoke_workflow.rs` reusing the same test harness pattern):
1. **Happy path (object input & output)**:
   - Parent workflow calls `invoke_workflow` passing `{ "x": 21 }`; child workflow transforms `$input.x * 2` and ends with `{ "doubled": 42 }`.
   - Parent reads `{{call.output.doubled}}` and `{{call.job_id}}` and completes; verify parent output has `42` and valid UUID `job_id`, and `list_children(parent_id)` returns the 1 completed child job.
2. **Default input (`input` omitted)**:
   - Calling `invoke_workflow` without `input` passes `{}` as `$input` to the child.
3. **Scalar / array input & output**:
   - Passing a non-map `input` (e.g. an array `[1, 2, 3]`) and returning a scalar/array from the child preserves the exact value in `output`.
4. **Child failure & `on_error` handling**:
   - Child fails → parent without `on_error` fails with `"sub-workflow failed: ..."`.
   - Child fails → parent with `on_error` wired recovers along `on_error` branch.
5. **Cycle prevention**:
   - Direct self-call (`A → A`) fails cleanly before spawning any child.
   - Indirect cycle (`A → B → A`) fails cleanly when `B` attempts to invoke `A`.
6. **Max depth enforcement**:
   - Configure `engine.max_event_depth = 2`, chain `A → B → C → D`: `A → B → C` reaches depth 2, and `C` invoking `D` fails cleanly with `"sub-job chain too deep (more than 2 levels, engine.max_event_depth)"`.
7. **Catalog check (`crates/caviar-server/tests/catalog_api_test.rs` if applicable)**:
   - Verify `invoke_workflow` appears in `GET /api/v1/nodes` under category `flow`.

---

## Files to Touch
- `crates/caviar-nodes/src/flow.rs`
- `crates/caviar-nodes/src/lib.rs`
- `crates/caviar-core/src/engine.rs`
- `crates/caviar-nodes/tests/invoke_workflow.rs` (new)
- `web/src/features/workflows/components/NodeInspector.tsx`
- `web/src/features/jobs/SubJobBadge.tsx`
- `docs/nodes/invoke_workflow.md` (new)
- `docs/nodes/README.md`

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
(cd web && bun install --frozen-lockfile && bun --bun run typecheck && bun --bun run lint && bun --bun run build)
```
