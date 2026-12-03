# Agent Context Memory & Reminders (`hctui.goal` / `hctui.summary`)

When running many coding agents in parallel across spaces, it is easy to forget
what a background agent was assigned to do by the time it finishes or asks for
input. `hctui` solves this without changing `herdr-core`, using the core's
existing synced terminal `labels` (`hc label` / `terminal.label`).

## 1. Label Convention & Naming Priority

| Label | Purpose |
| --- | --- |
| `hctui.goal` | Concise task goal / short title (what this agent is responsible for). |
| `hctui.summary` | Latest completion conclusion or waiting question (what it just finished or needs). |

Display priority (manual naming always wins):

1. Explicit manual name (pane name, tab name, or `terminal.name`)
2. `hctui.goal`
3. Program `live_title` (OSC title)
4. Program name (`agent`) / foreground command
5. Terminal `address` (e.g. `t7`)

For summary text, `hctui.summary` takes precedence and falls back to the
program's own OSC 7501 status message (`status.msg`) when absent.

## 2. Three-Layer UI Reminders

1. **Sidebar & Tabs**: Unnamed agent rows (in `Needs you` / `Done` / `Recently` /
   `Idle`) and working tab rows nested under Spaces show `hctui.goal` instead of
   opaque `t1` / `t2` addresses.
2. **Hover / Keyboard Context Preview Card**: Hovering with the mouse or
   stepping with `↑↓` in `Focus::Agents` / `Focus::Sidebar` over any agent with
   `goal` / `summary` / `message` pops a compact rounded card beside the sidebar
   without switching away from your active workspace:
   - Agent identity + status badge (`Done` / `Needs you` / `Working` / `Recently` / `Idle`) + elapsed time
   - **Goal**: what the agent is working on
   - **Summary**: what it just finished or what question it is waiting on
   - **Anchor**: Space + git branch (when known) + `Enter / Click` hint
3. **Completion Toast & Pane Top Bar**:
   - Attention toasts carry the agent's task short title and latest conclusion (and
     refresh live if the `Stop` hook writes `hctui.summary` right after the turn ends).
   - Inside a pane, the top bar keeps the bold program name (`claude` / `codex`)
     and softly renders `· <goal>` beside it (omitting cleanly when narrow).

## 3. Editing Notes Inside `hctui`

All edits write `hctui.goal` through `terminal.label`, syncing automatically to
every connected `hctui` / `herdr` client:

- **Right-click** an Agent row, a nested working `SpaceTab`, or a Pane →
  **Set note / goal**
- **Keyboard in sidebar** (`^B`, then on a working tab or in `Agents`): press `g`
- **Command palette** (`^P`): run `terminal.goal` (pass empty text to clear)
- **CLI**: `hc label <TERMINAL> "hctui.goal=Fix OAuth retry" "hctui.summary=Tests green"`

## 4. Automatic Collection via Claude Code Hooks

The repository ships a zero-dependency Python 3 hook script at:

```
scripts/hctui-agent-context-hook.py
```

What it does:
- **`UserPromptSubmit`**: When `$HC_TERMINAL_ID` is set and `hctui.goal` is still
  empty, cleans harness/path/image/filler noise, redacts common secret patterns,
  and writes a concise short title via `hc label "$HC_TERMINAL_ID" hctui.goal=...`.
  Never overwrites an existing or manually edited `hctui.goal`.
- **`Stop`**: Extracts the latest conclusion from `last_assistant_message` (or
  the tail of `transcript_path`) and writes `hctui.summary=...` (also backfilling
  `hctui.goal` if it was not yet set).
- **`Notification`**: Captures permission/question/waiting text into
  `hctui.summary=...` (enriching generic waiting prompts from the transcript when
  available).
- **Zero-blocking safety**: Outside `herdr-core` (no `$HC_TERMINAL_ID`) or on any
  error/timeout, exits `0` silently with no stdout output.

### Enabling in `~/.claude/settings.json`

Add the following `hooks` block to `~/.claude/settings.json` (replacing
`<HCTUI_REPO>` with your local checkout path or copied script path):

```json
{
  "hooks": {
    "UserPromptSubmit": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "python3 <HCTUI_REPO>/scripts/hctui-agent-context-hook.py"
          }
        ]
      }
    ],
    "Stop": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "python3 <HCTUI_REPO>/scripts/hctui-agent-context-hook.py"
          }
        ]
      }
    ],
    "Notification": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "python3 <HCTUI_REPO>/scripts/hctui-agent-context-hook.py"
          }
        ]
      }
    ]
  }
}
```

### Optional Async LLM Polishing (Off by Default)

By default the hook performs instant, zero-cost local extraction. If you want
asynchronous polishing into a ~10-character title + ~30-character summary, you
have **two** options — no local Ollama / Qwen required:

#### Option A: Reuse Claude Code's Own Dialog Model (Recommended, Zero Extra Server)

Claude Code automatically passes `ANTHROPIC_BASE_URL`, `ANTHROPIC_AUTH_TOKEN`
(or `ANTHROPIC_API_KEY`), and your configured fast/dialog models into hook
subprocesses. Enable reuse with a single env var (either in your shell or inline
in the hook command):

```sh
# Fast/Haiku tier already configured in Claude Code (ANTHROPIC_SMALL_FAST_MODEL / ANTHROPIC_DEFAULT_HAIKU_MODEL):
HCTUI_CONTEXT_LLM=claude python3 <HCTUI_REPO>/scripts/hctui-agent-context-hook.py

# Or reuse the exact model running in the current dialog (transcript / ANTHROPIC_MODEL / ~/.claude/settings.json):
HCTUI_CONTEXT_LLM=session python3 <HCTUI_REPO>/scripts/hctui-agent-context-hook.py

# Or pin any fast model from your dialog's model list while reusing ANTHROPIC_BASE_URL + auth:
HCTUI_CONTEXT_LLM_MODEL="cjadk/gemini-3.7-flash" python3 <HCTUI_REPO>/scripts/hctui-agent-context-hook.py
```

#### Option B: Custom Local OpenAI / Anthropic-Compatible Server

If you run Ollama / vLLM / LiteLLM locally:

```sh
export HCTUI_CONTEXT_LLM_URL="http://127.0.0.1:11434/v1/chat/completions"
export HCTUI_CONTEXT_LLM_MODEL="qwen2.5:3b"
# Optional:
# export HCTUI_CONTEXT_LLM_API_KEY="..."
# export HCTUI_CONTEXT_LLM_API_STYLE="openai"   # or "anthropic" (auto-detected from URL)
# export HCTUI_CONTEXT_LLM_TIMEOUT="6"
```

In both modes, the hook always writes the instant local label first, spawns a
detached background worker for LLM polishing, silently degrades on any failure,
and verifies before writing that it never clobbers a note you manually edited
in `hctui`.
