This has been live for a few days and it works great, but has margin for improvement, Ihave detected a bugs and had a few challenges while developing workflows. In this document I will list problems I faced, feaures I want and bugs I detected. I wan you then to research solutions, drill me for clarification and then write an implementation plan with multiple tasks so I can pass it to a cheaper model to implement.

# Items

## bug

- when i use the funcion "to_cents" in a transformer node to convert an amount from 11.99€ to cents, it becomes 1199.00€. I don't know if its the action problem or when displaying it in invoices screen.
- When showing a "Action Needed" form, the message text can be render outside of the body if its too wide. We need to wrap or have a scroll.

## challenges

- When using a LLM node with json parsing it can fail when we use a weaker model, because despite returning a valid json they don't always follow my instruction and return it with extra notes or wrapped inside a json block like ```json {...} ```, on top of that when it fails we can't see the output. So I purpose 2 changes:
  - When it fails to parse response as JSON, try to extract a substring by find the first '{' and matching it with the last '}' to extract the json block.
  - If even then we can't parse it, change UI to show the failed output

- When working in multiple nodes, it's hard to keep track of it's output format. I think we could develop a new system for complex times. My idea is to have a place where we declare a "struct" with a name and it's fields where we name them, define their type, if they are required and a description. Then we could assign them to nodes in the workflow (even if we don't validate them in runtime). For example, we could assign it to an input of a workflow, and when we run it manually, we have a form to fill instead of free text like today. We could use it in Await input nodes and in Transform nodes to have proper fields. Nodes that follow can then have hints on editor based on that.

- When a node returns an array, is tricky to work with it, we need a "for" node or other way to handle it, maybe sub jobs? I don't have concrete solution but I'm open to ideas

## new features

- I want a node specif for gemini models using their REST api and token from aistudio.google.com. It's my understanding that using the rest api we can ask a specific response format, so I want to explore that and understand if we could integrate it with the previous described complex types to have better output from LLM (my ai pro subscription offers 10€ month, it should cover my use cases)

- Invoices should be created by default as status "Undefined" and when linked to a ledger statement marked as paid. Not Paid status should only be manually set
