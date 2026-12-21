# Next release (v1.9.0)

Here we list all requested features we want to include in the next release and some more complex features to add. your job will be to write the implementation tasks in work/v1.9 (like we did for v1.8), the point is to use a cheaper model to implement each task. Before you write the tasks you should explore each and drill me for any option question or clarification. Because this is such a long list, you might want to follow the loop: pick item -> explore -> drill me -> write task -> pick next item. stop only when all tasks are created

# Features

1. **Lookback time input** ([#21](https://github.com/Davidblkx/caviar/issues/21), *planned in `work/v1.9/01`*): Add `NodeFieldUnit::Hours` to `proton_mail_reader.lookback_hours` and extend `DurationInput` / `FieldEditors` to accept whole-hour shorthands (`12h`, `3d`, `1w`, `2d 12h`) while storing integer hours and rejecting sub-hour units.
2. **Time builtin functions** ([#22](https://github.com/Davidblkx/caviar/issues/22), *planned in `work/v1.9/02`*): Add `now()`, `today()`, `is_after_today(date)`, and `is_before_today(date)` to the expression engine using the configured `general.timezone` (accepting `YYYY-MM-DD` and RFC 3339 inputs), and expose the `"time"` category in Studio's Expression Editor.
3. **Invoice status on create** ([#23](https://github.com/Davidblkx/caviar/issues/23), *planned in `work/v1.9/03`*): Expose optional manual `status` (`undefined`, `unpaid`, `cancelled`) on `finance_create_invoice` and render a `StructuredOrRaw` status dropdown in Studio's `NodeInspector` for both `finance_create_invoice` and `finance_update_invoice`.
