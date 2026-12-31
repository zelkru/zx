# Contributing

Thanks for helping. zx stays small and fast, so these rules are short too.

1. **Open an issue first** for anything new, and wait for a yes. Small fixes can go straight to a pull request.
2. **Send a pull request.** One topic each, from a branch of your fork. Say what changes and why, and link the issue.
3. **Write commits as** `type(scope): description`, for example `fix(files): skip empty folders`. The pull request title follows the same form.
   Types: `feat`, `fix`, `docs`, `style`, `refactor`, `perf`, `test`, `build`, `ci`, `chore`, `revert`.
4. **Run the checks.** With Docker and [mise](https://mise.jdx.dev): `mise run test` and `mise run lint`. Add a test when you fix a bug.
5. **Keep it light.** Explain any new dependency. Changes to search or startup should come with before and after timings.

## AI tools

Use them if you like. You are the author, so understand and test what you send.

- No AI co-authors or "generated with" lines in commits or pull requests.
- No assistant files, such as `CLAUDE.md`, `AGENTS.md`, `.claude/` or `.cursorrules`.

Every pull request is checked for rule 3 and these two. To check yours before you send it:

```sh
sh scripts/check-pr.sh origin/main
```

To remove a line from your last commit, use `git commit --amend`. For older ones, use `git rebase -i origin/main`.

Contributions are released under the [MIT license](LICENSE).
