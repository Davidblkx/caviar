# Caviar

## Overview

Caviar will be a rust application that will work as my personal assistant. The idea is to have it run on cheap VPS with docker and connect it to LLM's, email, telegram and other services and help me in multiple day to day tasks. The MVP version will read my email, lookup for invoices, store them in a folder and alert me for payments. In the future we will expand it to do more tasks

## Architecture

At its core, caviar will be a web application with a single user protected by password and also have support for authentication with long live tokens to allow a mobile app or other services to connect to it. The MPV will not have a mobile application.

### Tecnologies

It will be develop in Rust with Tokio, Dioxus and SQLite. Will be deployed in docker, and we will make use of the github registry to publish. The project is open source under MIT.

To connect to agents we will have support for multiple providers, for the MVP  it will be Gemini, Claude and OpenRouter. To make use of the google and anthropic we will need to explore a way to integrate with antigravity-cli and claude code cli. My idea for now is to develop a docker image with a small rust http side car + agy and claude code (probably a image for each). We need a proper research to understand how this tools work and their TOS, to understand if it's fair use

### Workflow

The tool will work a bit like n8n, in the way that we will have a group of "triggers", like receiving an email, a new file on a folder, a message in telgram, etc. When that trigger happens, an entry is created on the Queue Table and from there we will have "nodes" that do an action and pass work for another node. Because we want queues to survive docker restart, I'm thinking of having something like having a /workspace/<queue_id>/, where files related to queue are put and in the queue table we keep track of current node for a queue. Eventually we will have a way to create custom nodes with javascript and workflows using a custom language.

## MVP

The important part of the MVP is to have the right primitives to make it easy to add new nodes or triggers. The first workflow we will develop will be all in rust and it will send me a message in the telegram with the amount I paid to charge my car. For it to work we will need to lookup in my email for an email with the invoice (ProtonMail), parse PDF, specific node to read parsed PDF and node to send message, cleanup files. I don't think we will need an agent for this work. queue id is a UUID v7 

### Main work

- Create project
  - Decide how to split the project domains (keep in mind we will have a mobile app)
  - Decide model for nodes
  - Decide model for queue
  - Research how to handle authentication 
  - Define configuration format
  - Docker image
- Create github repo
  - create pipeline for PR validation
  - Create pipeline for publish Docker image
-  Publish to VPS
  - Define how to automatically update

### Nodes

#### Trigger node (ProtonMail)

In general trigger nodes will either be activated by a remote call (http request, telegram message) or in a timer. The point of trigger nodes it to create a queue entry, but it does not mean that every time they are activated an entry is created.

For this node we want to fetch a specific email from a specific sender sent in the last hour, and will have it running every hour. It wakes up -> search for email -> if found, creates entry -> Copy related files to /workspace/<queue_id>/

Entries are created with a topic: String, that topic defines the workflow that will run, worflows match topic 1-1, meaning that for 1 topic, there's only 1 or 0 workflows defined. A trigger node can create multiple queue entries allowing to call multiple workflows from a single run. In the MVP example we can have multiple emails since the last run and so, an entry is created for each.

#### PDF parser

The pdf parser will be a generic node that reads all /workspace/<queue_id>/*.pdf and for each creates a new file /workspace/<queue_id>/<name>.pdf.json with the output. (JSON might not be the right format, we need to explore what makes sense)

#### Value extractor

This one could make sense to use a cheap LLM, but to have an easier time, for the first version we will use a regex or custom parser. When the value is parsed it creates a message.json with the message to send

#### Message sender

This node, reads the message.json and sends it, thanks to our persistency, we could a mechnism to run this one multiple times until it has success (we might have network issues or the service be down)

#### Cleanup

This node deletes the queue entry (we might want to have a table for history, in that case, also creates an entry in it)
