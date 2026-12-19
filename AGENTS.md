Do not update README.md unless asked.

## Comments and documentation
- Prefer self-explanatory code over explanatory comments
- Only write comments that add information the code cannot easily express
- Update affected documentation when behavior changes

## Commits
- Ensure each commit represents one logical change
- Only write commit bodies that add meaningful information not apparent from the subject or the diff

## Workflow
For implementation tasks, reuse the worktree assigned to the task or create a dedicated one. When creating a task branch, fetch `origin` first and start from `origin/main` unless another base is specified.

Implement the change, run the relevant checks, and commit the changes. Push the task branch to `origin`, open a PR targeting `main`, and return the PR URL.
