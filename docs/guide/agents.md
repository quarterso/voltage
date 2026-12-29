# Agents and the command line

## The agent beside your code
Kernel runs the coding agent you already use, with your own login and plan. Kernel keeps no key. Pick one in Settings, **Coding agents**, or in the agent panel when more than one is on your computer. **Get it** installs the one you picked, with the line shown first.

| Agent | Takes your first words | Goes on with a session | Gets Kernel's tools |
|---|---|---|---|
| Claude Code | yes | yes | by itself |
| Codex | yes | yes | by itself |
| OpenCode | yes | yes | by itself |
| Qwen Code | yes | yes | by itself |
| Goose | yes | yes | by itself |
| GitHub Copilot, Gemini CLI, Grok Build, Cline | yes | yes | with one command |
| Cursor CLI, Kiro, Factory Droid | yes | yes | in its own settings |
| Amp, Crush, Aider | in its box | Crush only | Amp with one command |

No agent has been tried through a whole session in Kernel yet. Codex was installed with the button and started, up to its sign-in. All the others follow their makers' documents.

Kernel's tools let an agent see the timeline, problems, tasks, search, pull requests and checks, the review of changes, and why a line is there. It can take a checkpoint. It can never put files back: you do that.

Every turn on the timeline, through hooks, works with Claude Code. With another agent, take a checkpoint before you ask.

**Why** and the conversation page read Claude Code and Codex.

## The services you work with
**For your agent.** Settings, **Coding agents**: 27 services such as GitHub, Jira and Confluence, Slack, Linear, Asana, ClickUp, monday, Notion, Figma, Miro, Grafana, Sentry. **Add** runs the agent's own command in your terminal, and you sign in there. The buttons work with Claude Code and Codex. Slack lets in only agents it has approved.

**In Kernel itself.** Under **Git** stand your pull requests, checks and issues from GitHub or GitLab, and your open work in Jira. Rest the pointer on one to start a branch for it, or to hand it to your agent. Jira needs Atlassian's `acli` on your computer. It has not been tried with a real Jira yet.

## The command line
`kernel-cli` does much of what the window does, and more. The commands below print JSON. Many others print text, and take `--json`.

```
kernel-cli status
kernel-cli tasks
kernel-cli explain --path hardware/bom.csv
kernel-cli review --format text
kernel-cli review --format page     (the record, as one HTML page)
kernel-cli why --path src/filter.c --line 12
kernel-cli checkpoint --label "before the rewrite"
kernel-cli put-back --checkpoint 1a2b/3
```

The last one only shows a plan. To do it, give the plan's id back with `--yes`.

The other apps have a command line too: `voltage`, `pilot`, `statics` and `entropy`, as their guides show it. On Windows it is in the folder `cli` beside the app, such as `Voltage\cli\voltage.exe`. On a Mac it is `Voltage.app/Contents/MacOS/cli/voltage`, and on Linux `Voltage/cli/voltage`. Wave has `wave`. `kernel-cli` lies beside Kernel. Nothing is added to your PATH: name the whole path, or add that folder yourself. Every command of each: [Voltage](commands-voltage.md)

For any agent that speaks MCP, the server is `kernel-cli mcp --repo FOLDER`. `kernel-cli agents` prints the exact line for each one.

### Engineering checks for your agent
`quarter-tools` is a second MCP server. It gives an agent 40 calculations of Voltage, Statics and Entropy: dividers, filters, traces, beams, bolts, fatigue, sections, capability, intervals, sample sizes and more. It is not in the packages yet: build it with `cargo build --release -p agent-tools`. The capability tool gives no PASS for a process that is not stable on its control chart. It says Not checked, with the reason. A named person can say in Entropy why a point beyond 3 sigma stays. The tool takes no such reason from an agent.

```
quarter-tools --list                 the tools
quarter-tools                        the server, for your agent's settings
quarter-tools --folder measurements  it may also read columns of CSV files in this folder
```

Every answer has each value with its unit, the method, the assumptions, the verdict where you gave a limit, and what was not checked. An input that is missing, misspelled or outside of what a formula holds for is refused. The server writes no file, starts no program and opens no network connection.

`voltage mcp --root FOLDER` is a server for a board project. Your agent can list the files, read and simulate a KiCad schematic, run the board check and the bench check, check a drawing against its limits, compare two BOMs, measure a capture and use the calculators. It is read only and reads nothing outside FOLDER. The steps are in `apps/voltage/examples/agent/README.md`.

## In a pipeline
Most commands of `voltage`, `pilot`, `statics` and `entropy` share their exit codes: 0 the same or all passed, 1 differs, 2 refused, 3 a check failed, 5 something was not checked. A few differ, such as `entropy capability`, where 1 is a fail. The help of each command says which.

In a CMake project with presets, exit code 5 of `kernel-cli gate`, `size` and `stack` also means that a source is newer than the ELF, or that the ELF is of a different preset.

`entropy check FILE --json` has `parts` when checks.toml names a part column: `good`, `bad`, `not_checked`, `for_every_part` and `list`, where each part has `part`, `result` (good, bad, not_checked), `misses` and `why`. Rows count from 0. With a part column the exit code is 5 when a part is not checked, also when every check of the table passed.

`wave check SPEC.csv TABLE.txt --layout LAYOUT.txt --json` has a list `columns` with `column` and `read_as`. Read it before you use the results. `wave check --json` has a list `not_used` with `quantity` and `reason` when the file has names that Wave does not know.
