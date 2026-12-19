# HypeTerminal

Use the poteto-mode skill for any non-trivial task. Skip it for casual questions.

Project conventions live in `.claude/rules/`.

Browser testing goes through the verify-hypeterminal skill: the user's Carry Calibration Chrome (CDP 9222), signed trading on testnet only, at most 8 fund actions per run, signing agents one at a time (read-only agents can run in parallel). Reuse one tab per agent and navigate it, and kill the dev server and agent-browser daemons when the run ends.

For the Mac app, follow the [desktop instructions](AGENTS.md).
