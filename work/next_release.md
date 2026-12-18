# Next release (v1.7.0)

Here we list all requested features we want to include in the next release and some more complex features to add. your job will be to write the implementation tasks in work/v1.7 (like we did for v1.6), the point is to use a cheaper model to implement each task. Before you write the tasks you should explore each and drill me for any option question or clarification. Because this is such a long list, you might want to follow the loop: pick item -> explore -> drill me -> write task -> pick next item. stop only when all tasks are created

# Features

## Types for workflows ([#15](https://github.com/Davidblkx/caviar/issues/15))

- **Screen**: `/workflows/01a28922-4b9d-706d-8c06-716f1f703919`
- **Version**: `1.6.0`

Some types are only needed for a specific workflows, like for a llm node or to create a local variable with a transformer, so my suggestion is to have the types button inside a workflow to be scoped at the current workflow and only use the global types when we actually want to share information between types

## Ticket/Events ([#16](https://github.com/Davidblkx/caviar/issues/16))

- **Screen**: `/`
- **Version**: `1.6.0`

One feature that would go well with this tool is event management. We could be able to create events with a date, location and attached tickets. a ticket can be a file (pdf, image), a qr code or a link. then in the dashboard we could easily see upcoming concerts or other events
