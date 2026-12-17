//! `sql_query`: read-only SQL over Caviar's own database. The safety checks live in
//! [`caviar_storage::readonly`].

use async_trait::async_trait;
use caviar_core::node::{
    Node, NodeBranch, NodeCategory, NodeContext, NodeField, NodeFieldType as T, NodeOutcome,
};
use caviar_storage::readonly::run_readonly_query;
use rr_value::RRValue;

use crate::util::{map, opt, opt_i64, req_str, to_rr, try_node};

const DEFAULT_MAX_ROWS: i64 = 500;
const MAX_ROWS: i64 = 5000;

pub struct SqlQuery;

#[async_trait]
impl Node for SqlQuery {
    fn key(&self) -> &'static str {
        "sql_query"
    }
    fn name(&self) -> &'static str {
        "SQL query (read-only)"
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::IoExternal
    }
    fn description(&self) -> &'static str {
        "Runs a read-only SELECT query against Caviar's SQLite database. Returns rows as \
         objects plus `values` (first column) for direct use in decision nodes."
    }
    fn inputs(&self) -> Vec<NodeField> {
        vec![
            NodeField::required(
                "query",
                T::String,
                "One SELECT or WITH … SELECT statement (use ? for values from `params`)",
            ),
            NodeField::optional(
                "params",
                T::Array,
                "Values bound to the ? placeholders, in order",
            ),
            NodeField::optional("max_rows", T::Int, "Maximum rows to return (up to 5000)")
                .with_default(DEFAULT_MAX_ROWS),
        ]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        let output = || {
            vec![
                NodeField::required("rows", T::Array, "Rows as { column: value }"),
                NodeField::required("values", T::Array, "First column of each row"),
                NodeField::required("columns", T::Array, "Column names, in order"),
                NodeField::required("count", T::Int, "Number of rows returned"),
                NodeField::required("truncated", T::Bool, "Whether `max_rows` cut off more rows"),
            ]
        };
        vec![
            NodeBranch::new("ok", "Rows", "The query returned rows").with_output(output()),
            NodeBranch::new("empty", "Empty", "The query returned no rows").with_output(output()),
        ]
    }

    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let query = try_node!(req_str(&input, "query"));
        let params = match opt(&input, "params") {
            None => Vec::new(),
            Some(RRValue::Array(items)) => items
                .iter()
                .map(|v| serde_json::to_value(v).unwrap_or_default())
                .collect(),
            Some(other) => {
                return NodeOutcome::fail(format!(
                    "`params` must be an array, got {}",
                    other.type_name()
                ));
            }
        };
        let max_rows = try_node!(opt_i64(&input, "max_rows")).unwrap_or(DEFAULT_MAX_ROWS);
        if !(1..=MAX_ROWS).contains(&max_rows) {
            return NodeOutcome::fail(format!("`max_rows` must be between 1 and {MAX_ROWS}"));
        }

        let db = &ctx.services.db;
        let result = match run_readonly_query(db, query, &params, max_rows as usize).await {
            Ok(result) => result,
            Err(e) if e.is_transient() => {
                return NodeOutcome::retry(format!("could not run the query: {e}"));
            }
            Err(e) => return NodeOutcome::fail(format!("SQL query failed: {e}")),
        };
        let rows: Vec<serde_json::Map<_, _>> = result
            .rows
            .iter()
            .map(|row| {
                result
                    .columns
                    .iter()
                    .cloned()
                    .zip(row.iter().cloned())
                    .collect()
            })
            .collect();
        let values: Vec<_> = result.rows.iter().filter_map(|r| r.first()).collect();
        NodeOutcome::next(
            if rows.is_empty() { "empty" } else { "ok" },
            map([
                ("rows", to_rr(&rows)),
                ("values", to_rr(&values)),
                ("columns", to_rr(&result.columns)),
                ("count", RRValue::from(rows.len() as i64)),
                ("truncated", RRValue::from(result.truncated)),
            ]),
        )
    }
}
