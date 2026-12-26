---
name: Land Changes
description: Incorporate the changes into main, run when user says "land it"
---

Start with a clean working tree and committed changes on a topic branch.
Run `git rebase main` and resolve any conflicts before continuing.

Use `git worktree list` to find the worktree where `main` is checked out.
From that clean worktree, run `git merge --ff-only <topic-branch>`. If no
worktree has `main` checked out, switch to it with `git switch main` first.
