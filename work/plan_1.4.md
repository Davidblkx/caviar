In this document we will list the feaures we will work on v1.4. for each feature you should drill me (one at the time) for details until everything as cleared and we have no open questions. After this, create in work/v1.4/ the tasks to be implemented by a simpler model. like 1.3 we should have an index.md if overall instructions. During implementation sometimes this model can go a bit out of spec if it makes sense, so index should have a notes sections, so we can review it after all tasks are done. Note that we should work from main

# display dates

dates should always be displayed as YYYY-MM-DD, I notice it in packages screens but we should fix it everywhere

# handling missing values

when we evaluate a value in a node (like a transformer or switch) if we use a prop that don't exist, it should default to null instead of throwing an error

now with custom types, we can set a node to return optional properties and it's kind of messy to have the code full of $prop ?? null, we should only fail when it's a required field

# Modal editor

This is the biggest feature of this release. when we are editing an input (input or textarea) with expressions or templates, it becomes messy quickly

We should have a button close to this kind of inputs to open a modal with a proper editor, where we have the already build syntax validation, the list of available vars (like the button `{} var` already does) and functions (with description). selecting a var or function, adds it to where the cursor is. we should also explore if it makes sense to have a proper editor for json.

the modal should have save/cancel buttons

# Mascot

We have now a mascot assets/caviar.png, you have there more sizes. I want it to be the favicon and also to replace the current svg icon in the webapp title

# Download run

I would like to be able to export a workflow run to an json file so I can send it in a github bug report or to ask for help detect errors 

# Github integration

I want to be able to create feature requests in github from the app, my idea is that we could have a button at the bottom (next to the one to change theme) named "report" that would open a form with a few fields already filled (like current screen) and allow us to attach text files (json, txt) or event screen capture. This would create a new "Issue" in github that we could later turn into a bug or feature task. This would probably require a PAT so a new secret configuration. but I'm not sure if it's possible, so we should explore how far can we go
