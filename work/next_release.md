# Next release (v1.6.0)

Here we list all requested features we want to include in the next release and some more complex features to add. your job will be to write the implementation tasks in work/v1.6 (like we did for v1.5), the point is to use a cheaper model to implement each task. Before you write the tasks you should explore each and drill me for any option question or clarification. Because this is such a long list, you might want to follow the loop: pick item -> explore -> drill me -> write task -> pick next item. stop only when all tasks are created

# Features

## TIme input ([#13](https://github.com/Davidblkx/caviar/issues/13))

- **Screen**: `/workflows/01a253d3-cba4-7577-8438-ebf6f3c31e9a`
- **Version**: `1.5.0`

When using a duplicate node we need to input the ttl in seconds, but sometime we want minutes or hours, so would be nice to have a input helper that we could set 24h or 30m and it would convert to seconds

## Folders for types ([#14](https://github.com/Davidblkx/caviar/issues/14))

- **Screen**: `/types`
- **Version**: `1.5.0`

As the application grows we have so many types that it gets tricky to manage. We should introduce folders like for workflows. But contrary to workflows, types can have the same name in different folders, so we could have email/result and finance/result

## Conditional expression `if(cond, then_val, else_val)`

Add an `if(cond, then_val, else_val)` conditional function (short-circuiting, only evaluating the selected branch) to the expression language so workflows can branch inline on a boolean condition without needing a `switch` node.
