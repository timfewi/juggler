# Security

Run Juggler as an ordinary user in a project you trust. Use a dedicated
session for each agent and a private state directory. A session separates
data by name. Processes with the same OS identity can access each other's
files. Keep state outside version control and outside watched directories.

## Data flow

- The SQLite store holds watch paths and digests, progress metadata, item
  names, note text, dependency names, job statuses and event metadata.
  It is local and unencrypted. `forget` does not securely erase old bytes.
- File and tree watches operate under the selected root, reject symlinks
  and mount crossings, and return status and byte counts. A recursive watch
  includes hidden files. Select small, non-sensitive directories.
- `run` launches the exact program supplied by the CLI user with that user's
  permissions. It forwards standard streams. Keep private output out of an
  agent's terminal and use private logs when needed.
- `codex` explicitly sends the task and brief to the configured client.
  The client may send them to a remote provider. Live mode lets that client
  query the active focus, including archived items by name. Review the
  session before connecting. Treat retrieved text as untrusted data.
- The stdio server has no network listener, command runner or recursive
  registration tool. Prefer `serve --read-only`. Writable clients can
  replace notes and switch focus. Only explicitly allowed file paths can
  be registered through MCP. The allowlist does not restrict separate CLI
  commands, existing watches or other tools available to an agent.

## Reporting

Use the repository's private vulnerability reporting channel when available.
For a public issue share only a non-sensitive description. Never post
credentials, private logs, real state databases or exploit details publicly.
