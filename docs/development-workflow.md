# Development Workflow

How a Caviar release goes from idea to published. Each phase is usually a separate session, often with a different model. **Find the phase you were asked to do, read that section, and stop where it says.**

| Phase | Who | Result |
|---|---|---|
| [1. Collect](#1-collect) | Maintainer and any agent | Entries in `work/next_release.md` |
| [2. Plan](#2-plan) | Frontier model, with the maintainer | Task files in `work/v<version>/` |
| [3. Implement](#3-implement) | Workhorse model | One commit per task |
| [4. Review](#4-review) | Frontier model | Fixes, or new tasks |
| [5. Release](#5-release) | Any agent | Published GitHub Release, closed issues |

## Rules for every phase

- **Work directly on `main`**: no feature branches or pull requests unless the maintainer asks.
- **The maintainer starts each phase.** Finishing one is not a reason to start the next.
- **Never put `Closes #N`, `Fixes #N` or `Resolves #N` in a commit message.** GitHub would close the issue on push. Issues stay open until the release that contains them is published. Write `(#N)` instead.

## 1. Collect

`work/next_release.md` is the high-level list of features and bug fixes for the next release. It grows over time, as ideas come up and open GitHub issues are pulled in.

- Describe the problem and the wanted behavior, not the implementation.
- Link the GitHub issue when there is one: `([#24](https://github.com/Davidblkx/caviar/issues/24))`. The release phase uses these links to close issues.
- Record decisions already made, and questions still open.
- When pulling in issues, skip those already listed.

**Stop** after updating the document. Do not write tasks or code.

## 2. Plan

Turn `work/next_release.md` into tasks that a cheaper model can implement without making design decisions. Take one item at a time:

1. **Explore** the code the item touches.
2. **Drill the maintainer**: ask about every open question, option and unclear point. Do not guess.
3. **Write the task** in `work/v<version>/NN-short-name.md`.
4. Move to the next item, until every item has a task or was dropped by the maintainer.

Each task file is self-contained: dependencies, goal, detailed changes with exact file paths, tests, docs to update, and verification steps.

`work/v<version>/index.md` ties them together (see [`work/v1.10/index.md`](../work/v1.10/index.md) for an example):

- A link to this document, instead of a copy of its rules.
- Architectural decisions locked in while drilling.
- A table of tasks with their order, dependencies, issue numbers and a checkbox.
- An empty **Implementation Notes** section.

Commit the plan as `vX.Y: initialize implementation plan and documentation files`.

**Stop** once all tasks are written. Do not implement them.

## 3. Implement

1. Read `index.md`, then the task file. Follow the order and dependencies in the table.
2. Implement the task as written. If something important is missing or wrong, ask the maintainer.
3. Run the verification checklist in [`AGENTS.md`](../AGENTS.md).
4. Tick the task's checkbox (`☐` → `☑`) in `index.md`.
5. Record any deviation from the task under **Implementation Notes**, so the review can check it.
6. Commit each task separately, as `vX.Y task NN: <summary> (#N)`.

**Stop** when the tasks you were given are done. Do not bump the version or release.

## 4. Review

Check the implementation against the task files, the locked-in decisions and the Implementation Notes.

- **Small problems**: fix them directly and commit as `vX.Y review fixes: <summary>`.
- **Larger problems**: write new task files, add them to the table in `index.md`, and go back to [Implement](#3-implement).

**Stop** by telling the maintainer whether the version is ready, and what is left if not.

## 5. Release

Follow [`create-release.md`](create-release.md). It includes the two steps that close this workflow:

- **Resetting `work/next_release.md`** for the next version, in the release commit.
- **Closing the GitHub issues** that shipped, only after the release is published.
