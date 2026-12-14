# CLAUDE.md

## memHub (shared memory)

memHub is the shared memory graph every agent on this machine reads and writes. Project node: `project:aimtrainer`.

- **Session start:** `memhub_recall { query: "aimtrainer <task words>", budget: 1500 }` before opening many files or assuming project state.
- **Durable facts and decisions:** `/remember <text>`, or `memhub_save_note` with `parent: "project:aimtrainer"` and `tags: ["decision"]`.
- **Unfinished work:** leave one handoff note (`tags: ["handoff"]`): what is done, what is next, what to watch for.
- Notes are distilled facts, never transcripts, whole files or secrets.
- The server comes from `.mcp.json`: `node $MEMHUB_HOME/server/src/mcp.js` (stdio, local only, falls back to `../memHub`). Cloud sessions have no memHub; if the tools are missing, carry on without them.
