# Caviar

## MPV Conclusion and v1 introduction

In this project we have built an app following ./project.md and added to it multiple features. They all proved to work, but it was messy and hacked, now comes the time to refactor this for the v1  with proper mechanism and structure. This refactor will be a rewrite of the entire project. Except for the crates/caviar-proton-sidecar. We will work from main and push directly to it. We don't want any backward compability and will delete old data before deploying a new version to my server.

## What is caviar

Caviar is my personal assistant, it will have access to my emails, personal accounts, and other data and will help organize my schedule, keep track of my finances and alert of future expenses. It will be integrated with OpenRouter and use multiple agents to accomplish its tasks. It's design will be inspired by n8n, a node base no code application, but this one will be focus on my specific use case. In crates/trials you will find my playground with types layout and experiments that I will reference in this document

## Architeture

### Objectives

This will be mainly a web base application running on docker with small companion apps (android, maybe iOS). So we want to follow the classic backend + frontend using a REST api for communication. That can then be used by the companion apps to communicate with the backend. The web application will have all the features while companion apps will have a reduced set of features focus on reading data. This application will have a lot of personal information, and so we must ensure that the data is secure and not exposed to unauthorized users.

### Stack

- Server: AXUM (RUST)
- WebApp: REACT (TYPESCRIPT)
- Companion apps: ANDROID (Kotlin) iOS (Swift) - For the version 1.0 we will not create this apps so this document focus only on server + client

### Systems

Server will work on top AXUM + Tokio + Tower and SQLX as the database engine, and will run on Docker.

Web app will be a react application aimed at full desktop screens. We should still have some responsive design for smaller screen we can target 768 × 700 as the smallest we care for but only adjust to make things visible, 1920 × 1080 as a middle of the road, but focus on being best in ultra wide monitors.

**Authentication:** Despite having multiple users, they will be used only for queries and logic. For login we will have a single password defined in a environment var CAVIAR_PASSWORD. When the application starts, it hashes that variable and store it in memory. Meaning any login form only needs 1 field and to change the password, one must change the variable and restart the app (can't be done from the UI).

**Data:** Any data that needs to survive application survives must be stored in the path defined in environment var CAVIAR_DATA_FOLDER (defaults to .caviar/), so users can map it to a docker volume or host directory.

**Configuration:** Anything we need to configure in the application (except for password and data folder) must be stored in a JSON file config.json, and this file will be read at start and can be updated from an endpoint. In memory this file will be an RRValue (https://crates.io/crates/rr-value), and we will also declare some paths as "PRIVATE", and so, when returning the value for GET request, we replace the values with "**HIDDEN**". When the save endpoint is called, we replace "**HIDDEN**" back to in memory value. this allows UI to update this fields without exposing them outside of our app. So the config in memory must be something like struct InMemConfig { value: RRValue, hidden: Vec<String> }, where each string is a RRValue path (like "nodes.openrouter.token") that we will replace before returning it. In frontend 

**Node system:** This application will declare most of it business logic using a flexible and dynamic node based mechanism inspired in crates/trials/src/node.rs. We will create multiple node types using rust and then users can create custom workflows that execute a series of nodes. For each workflow run (job) a new entry will be created in Jobs table and will survive application restarts. So if I shutdow the server and restart it tomorrow, it will pickup any pending job. The way we start we start a job is manually (http call or clicking button in UI), using a timer (cron job) or application events (More on this later). Each job will have it's own disk folder workspace/<job_id>/, so any node that needs to create/edit files can use this space. We will have a config value that defines how this folders are cleared (we might want to debug nodes). Any job that has finish will be saved in a history table and removed from the jobs table so we can track them without keeping growing the jobs table forever. Some nodes might required connection to third party services (we have the example of crates/caviar-proton-sidecar another docker container for protonmail), any required configuration will live in config.json and passed to the node when we build it's instance. Nodes can be built with a "auto-retry" mechanism where when they fail to run, we can retry it later, this is usefull for nodes that depend on external services that might be overload or down.

We will have a "event" mechanism where when a node finish, can return a list of events to trigger, and other workflows can subscribe to it and jobs are started. The event mechanism will also be used for other parts of the application, for example we could have a event for when a row is added to a table like `<table_name>_created_item` and start jobs from that action

Workflows are stored in database and we will build a horizontal "canvas" where we can use drag and drop to add new nodes and connect they outputs to inputs. Despite nodes having a declared list of I/O, we allways have a single line connecting a branch with a node. The UI will have the list of fields that we can use and we allow the user to interpollate values from the output of one node to the input of another node. For example, lets say a node has the branch output: { value: Int, message: String }, and other node as an input { message: String }. We connect the branch to the node and in the message input write: "Hello, your session has finish for {{$value}}€ with message: {{$message}}" and if we wanted to reference a previous node, we could use <workflow_node_id>.<branch_key>.<path_to_output>. This should make it simple for the node orchestrator, because we build this values from NodeRunResult, where the simpler `$<output_field_name>` expands to the output value of the last node to run.

Nodes should be async and we should be able to configure how many concurrent jobs we have running. 

This are the nodes we will start with:

- ProtonMailReader, queries the crates/caviar-proton-sidecar for emails and return it list
- ProtonMailDownload, downloads attachments to the workspace of the current job
- OpenRouter, sends an input for a LLM and return it output
- Backup, copies files from the workspace to the persistent data folder
- Telegram, send a message in telegram to the configured channel
- PDFReader, creates a file.pdf.json from a pdf file
- FileUpload, allow user to upload files, like csv or plain text
- AwaitValidation, waits for user to confirm a message
- AwaitInput, waits for user to input a value
- Request, sends a request to a URL and returns the response
- ForEach, loops over a list of items and run
- Switch, conditionally runs a node based on a boolean expression with a default case for when all other cases fail
- Start, used to start a workflow
- End, used to end a workflow
- [Any node required to interact with other systems, like CRUD operations in a table or stuff like that]

We will also have a category system for nodes, but only used by the UI to group nodes together.

**Personal Finance system:** This system is responsible for managing personal finance data (crates/trials/src/finance.rs), including tracking expenses, income, budgets, savings, and generating financial reports. At it's core it uses a ledger system paired with an invoice management.

We will be able to manually create in the Webapp UI, users, accounts, credit cards, categories, add/update invoices, and add/update ledger entries.

Categories are used to classify expenses and income into different groups and allow to group them together for reporting and analysis or to calculate totals for budget.

A budget is a set of financial goals and limits for a given period of time. By default they only impact the UI were we can see how much we are spending and how close we are to our budget. Any kind of alert or notification will be triggered using a workflow.

Invoices are separate from ledger entries and are used to track payments due. Or payments that haven't been processed yet. We will have a separate system for consolidating invoices and updating ledger entries.

**Package Tracking:** Most of the times, invoices are for online shopping and we can have a package to receive. I want to keep track of that and so, we will also have a very simple mechanism (crates/trials/src/package.rs) for now and later might expand on it

### WebApp User interface

The web app will a a simple design focus on user experience and ease of use. Will support multiple themes and default to dark one in the same style of OneDark of Zed editor. It will have a lateral menu (we want to maximize use for widescreens) that can be collapsed
