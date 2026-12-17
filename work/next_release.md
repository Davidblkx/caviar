# Next release (v1.5.0)

Here we list all requested features we want to include in the next release and some more complex features to add. your job will be to write the implementation tasks in work/v1.5 (like we did for v1.4), the point is to use a cheaper model to implement each task. Before you write the tasks you should explore each and drill me for any option question or clarification. Because this is such a long list, you might want to follow the loop: pick item -> explore -> drill me -> write task -> pick next item. stop only when all tasks are created

# Features

## Add a list of upcoming payments ([#8](https://github.com/Davidblkx/caviar/issues/8))

- **Screen**: `/finance`
- **Version**: `1.4.0`

Would be nice to have a list of invoices that we will pay in the next 30 days

## Apply provider rules ([#9](https://github.com/Davidblkx/caviar/issues/9))

- **Screen**: `/finance?tab=categories`
- **Version**: `1.4.0`

Would be nice to be able to reapply all category rules again based on provider. It could have a checkbox to override current value or only update when it's empty

## Easy rule creation ([#10](https://github.com/Davidblkx/caviar/issues/10))

- **Screen**: `/finance?tab=invoices`
- **Version**: `1.4.0`

We could have a way to select 1 or more invoice and create rules for providers. 

the idea is that when we receive an invoice from a new provider and set a category we might want to create a rule right there

## Bulk editing ([#11](https://github.com/Davidblkx/caviar/issues/11))

- **Screen**: `/finance?tab=invoices`
- **Version**: `1.4.0`

We should be able to change a field for multiple invoices, it could work in multiple steps like, select invoices -> bulk change -> set values for some fields -> update this fields for each selected

## Node select dialog ([#12](https://github.com/Davidblkx/caviar/issues/12))

- **Screen**: `/workflows`
- **Version**: `1.4.0`

When we drag a node output and don't drop it in a node entry we could show a dialog with all the nodes and a search bar.If the user selects one we add it to the canvas with the connection created between the two

## Invokable Workflows

We have types, and a foreach node that calls sub-jobs by invoking a workflow. Now we should create a node that just invokes a workflow and passes it a value. This should allow us to split big workflows and make it easier to test part of workflows. it should have a max deep so we avoid stackoverflows

## Folders for workflows

As we add more and more workflows, would be nice to be able to have folders to organize them. Workflow names must still be unique and when we use them in a for each node we still reference them by name. Meaning that folders are just so we can visually organize them. We should be able to create folders, edit name or delete. when we delete, workflows inside are moved to the parent folder

## Decision models, sql and enum types

This will be the flag feature of this release, it's complex but should be a big improvement. Today a lot of work done is to use cheaper models to extract information and for classification. For classification we use to detect if an email has invoices, whats the status of a delivery, what kind of transaction it is. It works ok but the reality is that gemini has a even cheaper model the decision 2 (https://aistudio.google.com/docs/decisions-api) it has support for true/false, pick from a list and rating inputs and it's only 0.10€ for 1M input tokens and we don't pay for output. I belive this will be an handfull tool and we should have a specific node for it that makes use of the gemini api key we already have. One challendge is that we don't have a enum type, we can make it work by having the field description list all possabilities (e.g. package status: ordered, shipped, in_transit, out_for_delivery, delivered or cancelled, default to ordered). the problem is that for values in sql db we have no way to use them and one big use case is to fetch the list of invoice categories and ask this model to pick one. 

With all of this, is not clear to me how we should model this, is it a new "enum" type? or just a normal list that we fetch from db? how does this decision model works for multiple items, lets say I have a list of invoices without category and want to pick one for each, is this 1 request for all or 1 per invoice?
