#!/usr/bin/env python3
"""Claude Code hook for automatic hctui agent context labels (`hctui.goal` / `hctui.summary`).

Zero third-party dependencies (Python 3 stdlib only), zero-latency local extraction
by default, silent no-op outside `herdr-core` (`$HC_TERMINAL_ID` unset) or on any error.

Events supported (stdin JSON from Claude Code hooks):
  - UserPromptSubmit: extracts a concise task title into `hctui.goal` ONLY when
                      `hctui.goal` is not yet set (never overwrites manual notes).
  - Stop:             extracts the latest conclusion into `hctui.summary` (and
                      backfills `hctui.goal` from the transcript if still empty).
  - Notification:     extracts the waiting question / permission reason into
                      `hctui.summary`.

Optional async local LLM refinement (disabled by default):
  Set `HCTUI_CONTEXT_LLM_URL` (and `HCTUI_CONTEXT_LLM_MODEL`) to asynchronously
  polish labels into a ~10-char title + ~30-char summary via a local OpenAI- or
  Anthropic-compatible endpoint without ever blocking Claude Code.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import unicodedata
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any

LABEL_GOAL = "hctui.goal"
LABEL_SUMMARY = "hctui.summary"

GOAL_MAX_WIDTH = 28
SUMMARY_MAX_WIDTH = 72
HC_TIMEOUT_SECS = 2.0

META_SLASH_COMMANDS = {
    "/clear",
    "/compact",
    "/help",
    "/model",
    "/status",
    "/cost",
    "/exit",
    "/quit",
    "/config",
    "/memory",
    "/fast",
    "/vim",
    "/doctor",
    "/login",
    "/logout",
    "/permissions",
    "/init",
    "/resume",
}

TRIVIAL_PROMPTS = {
    "ok",
    "okay",
    "yes",
    "no",
    "y",
    "n",
    "sure",
    "continue",
    "go",
    "go on",
    "go ahead",
    "lgtm",
    "thanks",
    "thank you",
    "thx",
    "done",
    "好",
    "好的",
    "嗯",
    "是的",
    "对",
    "可以",
    "行",
    "继续",
    "继续吧",
    "谢谢",
    "确认",
    "同意",
    "没问题",
}

GENERIC_WAITING_PATTERNS = (
    "waiting for your input",
    "waiting for input",
    "needs your input",
    "claude is waiting",
    "idle",
)

# XML-like harness/context wrapper blocks whose entire body is non-task noise.
STRIP_BLOCK_TAGS = (
    "system-reminder",
    "ide_opened_file",
    "ide_selection",
    "local-command-stdout",
    "local-command-caveat",
    "persona-context",
    "workspace_repositories",
    "thinking",
    "antThinking",
)

# Conversational filler prefixes to peel off so the goal begins with the real task.
FILLER_PREFIX_RE = re.compile(
    r"^(?:"
    r"你好[，,。!！\s]*|"
    r"您好[，,。!！\s]*|"
    r"麻烦你?帮我\s*|麻烦你?\s*|"
    r"请你?帮我\s*|帮我\s*|给我\s*|"
    r"请问\s*|能不能帮我\s*|可以帮我\s*|"
    r"我想让你\s*|我需要你\s*|请\s*|"
    r"(?:hi|hey|hello)[,!\s]+|"
    r"(?:please|pls)[,\s]+|"
    r"(?:can|could|would)\s+you\s+(?:please\s+)?|"
    r"(?:help\s+me\s+(?:to\s+)?)|"
    r"(?:i\s+(?:want|need)\s+you\s+to\s+)"
    r")",
    re.IGNORECASE,
)

# Secret patterns redacted before any text is written to terminal labels.
SECRET_PATTERNS = (
    (re.compile(r"\b(?:sk-[A-Za-z0-9_-]{16,}|gh[pousr]_[A-Za-z0-9]{16,}|glpat-[A-Za-z0-9_-]{12,}|AKIA[0-9A-Z]{16})\b"), "[REDACTED]"),
    (re.compile(r"\bBearer\s+[A-Za-z0-9._~+/=-]{12,}", re.IGNORECASE), "Bearer [REDACTED]"),
    (
        re.compile(
            r"\b(api[_-]?key|token|secret|password|passwd|access[_-]?key)\s*([:=])\s*['\"]?[^\s'\",;]{6,}['\"]?",
            re.IGNORECASE,
        ),
        r"\1\2[REDACTED]",
    ),
)

CONCLUSION_KEYWORDS = (
    "已完成",
    "已修复",
    "已提交",
    "已更新",
    "已合并",
    "已实现",
    "已通过",
    "全部通过",
    "测试通过",
    "零告警",
    "结论",
    "总结",
    "需要确认",
    "请确认",
    "请问",
    "是否",
    "失败",
    "报错",
    "阻塞",
    "done",
    "fixed",
    "completed",
    "implemented",
    "passed",
    "failed",
    "blocked",
    "confirm",
    "summary",
    "conclusion",
)

LOW_SIGNAL_PREFIX_RE = re.compile(
    r"^(?:"
    r"好的[，,。!！\s]*(?:我先|我来|让我)|"
    r"收到[，,。!！\s]*|"
    r"明白[，,。!！\s]*|"
    r"sure[,.!\s]*(?:i(?:'ll|\s+will)|let\s+me)|"
    r"let\s+me\s+(?:check|look|read|inspect|first)|"
    r"i(?:'ll|\s+will)\s+(?:check|look|read|start|inspect)"
    r")",
    re.IGNORECASE,
)


def char_width(ch: str) -> int:
    if not ch:
        return 0
    if unicodedata.combining(ch) or unicodedata.category(ch) in ("Cc", "Cf"):
        return 0
    return 2 if unicodedata.east_asian_width(ch) in ("W", "F") else 1


def display_width(text: str) -> int:
    return sum(char_width(ch) for ch in text)


def truncate_width(text: str, max_width: int) -> str:
    if max_width <= 0:
        return ""
    if display_width(text) <= max_width:
        return text
    if max_width == 1:
        return "…"
    out: list[str] = []
    used = 0
    for ch in text:
        w = char_width(ch)
        if used + w + 1 > max_width:
            break
        out.append(ch)
        used += w
    return "".join(out).rstrip(" ,，、:：;；-—") + "…"


def redact_secrets(text: str) -> str:
    cleaned = text
    for pattern, repl in SECRET_PATTERNS:
        cleaned = pattern.sub(repl, cleaned)
    return cleaned


def _shorten_path_match(match: re.Match[str]) -> str:
    raw = match.group(0)
    parts = [p for p in re.split(r"[/\\]", raw) if p]
    if not parts:
        return ""
    last = parts[-1]
    # Keep a concise file/module name if it looks like a filename, else drop long dir noise.
    if "." in last and len(last) <= 32:
        return last
    return last if len(parts) <= 2 and len(last) <= 24 else ""


def clean_text_noise(raw: str) -> str:
    if not raw:
        return ""
    text = raw
    for tag in STRIP_BLOCK_TAGS:
        text = re.sub(rf"<{tag}\b[^>]*>.*?</{tag}>", " ", text, flags=re.IGNORECASE | re.DOTALL)
    # Strip remaining wrapper tags (e.g. <pasted_content id="...">, <command-name>, <hc ...>) while preserving inner text.
    text = re.sub(r"</?(?:pasted_content|command-name|command-message|command-args|hc)\b[^>]*>", " ", text, flags=re.IGNORECASE)
    # Strip fenced code blocks (keep fallback if nothing outside code blocks).
    without_code = re.sub(r"```[\s\S]*?```", " ", text)
    if without_code.strip():
        text = without_code
    else:
        text = re.sub(r"```[^\n]*\n?", " ", text)
    # Strip image / paste placeholders and data URIs.
    text = re.sub(r"!\[[^\]]*\]\([^)]*\)", " ", text)
    text = re.sub(r"\[(?:Image|Pasted text|Attachment|Screenshot)[^\]]*\]", " ", text, flags=re.IGNORECASE)
    text = re.sub(r"data:image/[a-zA-Z0-9.+-]+;base64,[A-Za-z0-9+/=]+", " ", text)
    # Strip URLs.
    text = re.sub(r"https?://\S+", " ", text)
    # Shorten long Unix/Windows paths (at least 2 segments) to avoid eating the title budget.
    text = re.sub(r"(?:~|(?<![A-Za-z0-9._-]))(?:/[A-Za-z0-9._@+-]+){2,}/?", _shorten_path_match, text)
    text = re.sub(r"[A-Za-z]:\\(?:[^\s\\]+\\){2,}[^\s\\]*", _shorten_path_match, text)
    # Strip inline markdown syntax while preserving text.
    text = re.sub(r"\[([^\]]+)\]\([^)]*\)", r"\1", text)
    text = re.sub(r"[`*_~]+", "", text)
    text = redact_secrets(text)
    return text


def _normalize_line(line: str) -> str:
    line = re.sub(r"^\s*(?:#{1,6}\s+|[-*•+]\s+|\d+[.)]\s+|>\s+)+", "", line)
    line = re.sub(r"\s+", " ", line).strip()
    return line


def extract_goal(prompt: str, max_width: int = GOAL_MAX_WIDTH) -> str | None:
    if not prompt or not prompt.strip():
        return None
    stripped = prompt.strip()
    first_token = stripped.split()[0].lower()
    if first_token in META_SLASH_COMMANDS:
        return None
    if stripped.startswith("/") and len(stripped.split()) == 1:
        # Bare slash command without task description.
        return None
    if stripped.startswith("/"):
        stripped = stripped.lstrip("/")

    cleaned = clean_text_noise(stripped)
    candidates = [_normalize_line(ln) for ln in cleaned.splitlines()]
    candidates = [ln for ln in candidates if ln and not re.fullmatch(r"[-=_*#`|:.\s]+", ln)]
    if not candidates:
        return None

    chosen = candidates[0]
    # Peel off conversational filler prefixes (up to 3 passes for chained greetings).
    for _ in range(3):
        updated = FILLER_PREFIX_RE.sub("", chosen).strip()
        if updated == chosen or not updated:
            break
        chosen = updated

    # Take the first concise clause when multiple sentences are packed on one line.
    parts = [p.strip() for p in re.split(r"[。！？!?；;\n]+", chosen) if p.strip()]
    if parts:
        chosen = parts[0]
        if display_width(chosen) < 6 and len(parts) > 1:
            chosen = f"{chosen} {parts[1]}"

    chosen = chosen.strip(" \t\r\n，,。.:：;；\"'“”‘’()（）[]【】")
    if not chosen or chosen.lower() in TRIVIAL_PROMPTS:
        return None
    if display_width(chosen) < 3:
        return None
    return truncate_width(chosen, max_width)


def extract_summary(text: str, max_width: int = SUMMARY_MAX_WIDTH) -> str | None:
    if not text or not text.strip():
        return None
    cleaned = clean_text_noise(text)
    lines: list[str] = []
    for raw_line in cleaned.splitlines():
        line = _normalize_line(raw_line)
        if not line:
            continue
        if re.fullmatch(r"[-=_*#`|:.\s]+", line):
            continue
        if line.startswith("|") and line.endswith("|"):
            continue
        if display_width(line) < 4:
            continue
        lines.append(line)
    if not lines:
        return None

    # Filter out pure transitional filler when better lines exist.
    substantive = [ln for ln in lines if not LOW_SIGNAL_PREFIX_RE.match(ln)]
    pool = substantive if substantive else lines

    # Prefer a clear question (if ending with ?/？ near the end) or conclusion line.
    chosen: str | None = None
    for ln in reversed(pool[-4:]):
        if ln.endswith(("?", "？")) and display_width(ln) >= 6:
            chosen = ln
            break
    if chosen is None:
        best_score = -1
        for idx, ln in enumerate(pool):
            lower = ln.lower()
            score = 0
            if any(kw in lower or kw in ln for kw in CONCLUSION_KEYWORDS):
                score += 10
            if idx == 0:
                score += 2
            if idx == len(pool) - 1:
                score += 3
            if 10 <= display_width(ln) <= max_width + 20:
                score += 2
            if score > best_score:
                best_score = score
                chosen = ln
    if not chosen:
        chosen = pool[0]

    chosen = re.sub(r"^(?:总结|结论|摘要|Summary|Conclusion|Result)\s*[:：]\s*", "", chosen, flags=re.IGNORECASE)
    chosen = re.sub(r"\s+", " ", chosen).strip()
    if not chosen:
        return None
    return truncate_width(chosen, max_width)


def _content_to_text(content: Any) -> str:
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        parts: list[str] = []
        for item in content:
            if isinstance(item, str):
                parts.append(item)
            elif isinstance(item, dict) and item.get("type") == "text":
                txt = item.get("text")
                if isinstance(txt, str) and txt.strip():
                    parts.append(txt)
        return "\n".join(parts)
    return ""


def _record_role_and_text(record: dict[str, Any]) -> tuple[str | None, str]:
    rec_type = record.get("type")
    msg = record.get("message")
    if isinstance(msg, dict):
        role = msg.get("role") or rec_type
        text = _content_to_text(msg.get("content"))
        if isinstance(role, str) and text.strip():
            return role.lower(), text
    role = record.get("role") or rec_type
    text = _content_to_text(record.get("content"))
    if isinstance(role, str) and text.strip():
        return role.lower(), text
    return None, ""


def extract_from_transcript(transcript_path: str | None) -> tuple[str | None, str | None]:
    """Reads first user prompt and latest assistant text from a Claude JSONL transcript."""
    if not transcript_path:
        return None, None
    path = Path(transcript_path)
    if not path.is_file():
        return None, None

    first_user: str | None = None
    last_assistant: str | None = None

    try:
        size = path.stat().st_size
        # Read head (up to 128 KiB) for the first user prompt.
        with path.open("rb") as fh:
            head = fh.read(131_072)
        for raw_line in head.decode("utf-8", errors="ignore").splitlines():
            raw_line = raw_line.strip()
            if not raw_line:
                continue
            try:
                rec = json.loads(raw_line)
            except json.JSONDecodeError:
                continue
            if not isinstance(rec, dict) or rec.get("isMeta"):
                continue
            role, text = _record_role_and_text(rec)
            if role == "user" and text.strip():
                if extract_goal(text):
                    first_user = text
                    break

        # Read tail (up to 256 KiB) for the latest assistant message.
        with path.open("rb") as fh:
            if size > 262_144:
                fh.seek(size - 262_144)
                fh.readline()  # discard partial line
            tail = fh.read()
        for raw_line in reversed(tail.decode("utf-8", errors="ignore").splitlines()):
            raw_line = raw_line.strip()
            if not raw_line:
                continue
            try:
                rec = json.loads(raw_line)
            except json.JSONDecodeError:
                continue
            if not isinstance(rec, dict):
                continue
            role, text = _record_role_and_text(rec)
            if role == "assistant" and text.strip():
                last_assistant = text
                break
    except OSError:
        return first_user, last_assistant

    return first_user, last_assistant


def extract_notification_summary(payload: dict[str, Any], max_width: int = SUMMARY_MAX_WIDTH) -> str | None:
    message = str(payload.get("message") or "").strip()
    title = str(payload.get("title") or "").strip()
    notif_type = str(payload.get("notification_type") or "").strip().lower()

    lower_msg = message.lower()
    is_generic = not message or any(pat in lower_msg for pat in GENERIC_WAITING_PATTERNS) or notif_type == "idle_prompt"
    if is_generic:
        _, last_assistant = extract_from_transcript(payload.get("transcript_path"))
        if last_assistant:
            extracted = extract_summary(last_assistant, max_width=max_width)
            if extracted:
                return extracted

    if message:
        if title and title.lower() not in lower_msg and title.lower() not in ("claude", "claude code"):
            combined = f"{title}: {message}"
        else:
            combined = message
        return extract_summary(combined, max_width=max_width)
    if title:
        return extract_summary(title, max_width=max_width)
    return None


def find_hc_bin() -> str | None:
    override = os.environ.get("HCTUI_HC_BIN")
    if override:
        return override
    found = shutil.which("hc")
    if found:
        return found
    for candidate in (Path.home() / ".local/bin/hc", Path("/usr/local/bin/hc")):
        if candidate.is_file() and os.access(candidate, os.X_OK):
            return str(candidate)
    return None


def hc_get_labels(terminal_id: str, hc_bin: str | None = None) -> dict[str, str]:
    exe = hc_bin or find_hc_bin()
    if not exe:
        return {}
    try:
        proc = subprocess.run(
            [exe, "get", terminal_id, "--json"],
            capture_output=True,
            text=True,
            timeout=HC_TIMEOUT_SECS,
            check=False,
        )
        if proc.returncode != 0 or not proc.stdout.strip():
            return {}
        data = json.loads(proc.stdout)
        labels = data.get("labels")
        if isinstance(labels, dict):
            return {str(k): str(v) for k, v in labels.items() if isinstance(v, str)}
    except (OSError, subprocess.SubprocessError, json.JSONDecodeError):
        return {}
    return {}


def hc_set_labels(terminal_id: str, labels: dict[str, str], hc_bin: str | None = None) -> bool:
    if not labels:
        return False
    exe = hc_bin or find_hc_bin()
    if not exe:
        return False
    args = [exe, "label", terminal_id] + [f"{k}={v}" for k, v in labels.items()]
    try:
        proc = subprocess.run(
            args,
            capture_output=True,
            text=True,
            timeout=HC_TIMEOUT_SECS,
            check=False,
        )
        return proc.returncode == 0
    except (OSError, subprocess.SubprocessError):
        return False


def _llm_config() -> dict[str, Any] | None:
    url = os.environ.get("HCTUI_CONTEXT_LLM_URL", "").strip()
    if not url:
        return None
    model = os.environ.get("HCTUI_CONTEXT_LLM_MODEL", "").strip() or "qwen2.5:3b"
    api_key = os.environ.get("HCTUI_CONTEXT_LLM_API_KEY", "").strip()
    style = os.environ.get("HCTUI_CONTEXT_LLM_API_STYLE", "").strip().lower()
    if style not in ("openai", "anthropic"):
        style = "anthropic" if (url.rstrip("/").endswith("/messages") or "anthropic" in url.lower()) else "openai"
    try:
        timeout = max(1.0, min(30.0, float(os.environ.get("HCTUI_CONTEXT_LLM_TIMEOUT", "6"))))
    except ValueError:
        timeout = 6.0
    return {"url": url, "model": model, "api_key": api_key, "style": style, "timeout": timeout}


def build_llm_request(config: dict[str, Any], prompt_text: str, reply_text: str) -> tuple[dict[str, str], bytes]:
    instruction = (
        "Extract ultra-concise task context for a terminal sidebar. "
        "Reply with ONLY a JSON object: {\"goal\": \"<=10 CJK chars or <=24 ASCII chars task title\", "
        "\"summary\": \"<=30 CJK chars or <=68 ASCII chars latest result or question\"}. "
        "Omit empty fields. Match the input language. Never include secrets or file paths."
    )
    user_parts: list[str] = []
    if prompt_text:
        user_parts.append(f"User task:\n{prompt_text[:800]}")
    if reply_text:
        user_parts.append(f"Latest assistant reply:\n{reply_text[:1200]}")
    user_msg = "\n\n".join(user_parts)

    headers = {"Content-Type": "application/json", "User-Agent": "hctui-context-hook/1"}
    if config["style"] == "anthropic":
        if config["api_key"]:
            headers["x-api-key"] = config["api_key"]
        headers["anthropic-version"] = "2023-06-01"
        body = {
            "model": config["model"],
            "max_tokens": 120,
            "system": instruction,
            "messages": [{"role": "user", "content": user_msg}],
        }
    else:
        if config["api_key"]:
            headers["Authorization"] = f"Bearer {config['api_key']}"
        body = {
            "model": config["model"],
            "temperature": 0.1,
            "max_tokens": 120,
            "messages": [
                {"role": "system", "content": instruction},
                {"role": "user", "content": user_msg},
            ],
        }
    return headers, json.dumps(body, ensure_ascii=False).encode("utf-8")


def parse_llm_response(raw_body: bytes, style: str) -> dict[str, str]:
    try:
        data = json.loads(raw_body.decode("utf-8", errors="ignore"))
    except json.JSONDecodeError:
        return {}
    if not isinstance(data, dict):
        return {}

    content = ""
    if style == "anthropic":
        content = _content_to_text(data.get("content"))
    else:
        choices = data.get("choices")
        if isinstance(choices, list) and choices:
            msg = choices[0].get("message") if isinstance(choices[0], dict) else None
            if isinstance(msg, dict):
                content = str(msg.get("content") or "")

    if not content.strip():
        return {}
    match = re.search(r"\{[\s\S]*\}", content)
    if not match:
        return {}
    try:
        parsed = json.loads(match.group(0))
    except json.JSONDecodeError:
        return {}
    if not isinstance(parsed, dict):
        return {}

    result: dict[str, str] = {}
    raw_goal = parsed.get("goal")
    if isinstance(raw_goal, str) and raw_goal.strip():
        goal = truncate_width(_normalize_line(redact_secrets(raw_goal)), GOAL_MAX_WIDTH)
        if goal:
            result[LABEL_GOAL] = goal
    raw_summary = parsed.get("summary")
    if isinstance(raw_summary, str) and raw_summary.strip():
        summary = truncate_width(_normalize_line(redact_secrets(raw_summary)), SUMMARY_MAX_WIDTH)
        if summary:
            result[LABEL_SUMMARY] = summary
    return result


def call_local_llm(config: dict[str, Any], prompt_text: str, reply_text: str) -> dict[str, str]:
    headers, payload = build_llm_request(config, prompt_text, reply_text)
    req = urllib.request.Request(config["url"], data=payload, headers=headers, method="POST")
    try:
        with urllib.request.urlopen(req, timeout=config["timeout"]) as resp:
            return parse_llm_response(resp.read(65_536), config["style"])
    except (OSError, urllib.error.URLError, ValueError):
        return {}


def spawn_async_refiner(job: dict[str, Any]) -> None:
    """Launches a detached child worker for optional LLM refinement; never blocks."""
    try:
        env = os.environ.copy()
        env["HCTUI_REFINE_JOB"] = json.dumps(job, ensure_ascii=False)
        subprocess.Popen(
            [sys.executable, os.path.abspath(__file__), "--refine-worker"],
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            start_new_session=True,
            close_fds=True,
        )
    except OSError:
        pass


def run_refine_worker(job: dict[str, Any], llm_fn=call_local_llm, get_labels_fn=hc_get_labels, set_labels_fn=hc_set_labels) -> dict[str, str]:
    config = _llm_config()
    if not config:
        return {}
    terminal_id = str(job.get("terminal_id") or "").strip()
    if not terminal_id:
        return {}
    refined = llm_fn(config, str(job.get("prompt") or ""), str(job.get("reply") or ""))
    if not refined:
        return {}

    current = get_labels_fn(terminal_id)
    to_write: dict[str, str] = {}
    if LABEL_GOAL in refined and job.get("allow_goal"):
        expected_goal = str(job.get("expected_goal") or "")
        existing_goal = current.get(LABEL_GOAL, "").strip()
        # Guard: never clobber a manual note the user edited while the LLM ran.
        if not existing_goal or existing_goal == expected_goal:
            to_write[LABEL_GOAL] = refined[LABEL_GOAL]
    if LABEL_SUMMARY in refined and job.get("allow_summary"):
        expected_summary = str(job.get("expected_summary") or "")
        existing_summary = current.get(LABEL_SUMMARY, "").strip()
        if not existing_summary or existing_summary == expected_summary:
            to_write[LABEL_SUMMARY] = refined[LABEL_SUMMARY]

    if to_write:
        set_labels_fn(terminal_id, to_write)
    return to_write


def handle_hook(
    payload: dict[str, Any],
    terminal_id: str | None = None,
    event_override: str | None = None,
    get_labels_fn=hc_get_labels,
    set_labels_fn=hc_set_labels,
    spawn_refiner_fn=spawn_async_refiner,
) -> dict[str, str]:
    tid = (terminal_id if terminal_id is not None else os.environ.get("HC_TERMINAL_ID", "")).strip()
    if not tid:
        return {}

    event = (event_override or str(payload.get("hook_event_name") or "")).strip()
    to_write: dict[str, str] = {}
    llm_job: dict[str, Any] | None = None

    if event == "UserPromptSubmit":
        prompt = str(payload.get("prompt") or "")
        existing = get_labels_fn(tid)
        if not existing.get(LABEL_GOAL, "").strip():
            goal = extract_goal(prompt)
            if goal:
                to_write[LABEL_GOAL] = goal
                if _llm_config():
                    llm_job = {
                        "terminal_id": tid,
                        "prompt": clean_text_noise(prompt),
                        "reply": "",
                        "allow_goal": True,
                        "allow_summary": False,
                        "expected_goal": goal,
                    }

    elif event == "Stop":
        last_reply = str(payload.get("last_assistant_message") or "").strip()
        first_user: str | None = None
        if not last_reply:
            first_user, transcript_reply = extract_from_transcript(payload.get("transcript_path"))
            last_reply = transcript_reply or ""
        summary = extract_summary(last_reply)
        if summary:
            to_write[LABEL_SUMMARY] = summary

        existing = get_labels_fn(tid)
        allow_goal = False
        expected_goal = ""
        if not existing.get(LABEL_GOAL, "").strip():
            if first_user is None:
                first_user, _ = extract_from_transcript(payload.get("transcript_path"))
            if first_user:
                goal = extract_goal(first_user)
                if goal:
                    to_write[LABEL_GOAL] = goal
                    allow_goal = True
                    expected_goal = goal

        if to_write and _llm_config():
            llm_job = {
                "terminal_id": tid,
                "prompt": clean_text_noise(first_user or ""),
                "reply": clean_text_noise(last_reply),
                "allow_goal": allow_goal,
                "allow_summary": LABEL_SUMMARY in to_write,
                "expected_goal": expected_goal,
                "expected_summary": to_write.get(LABEL_SUMMARY, ""),
            }

    elif event == "Notification":
        summary = extract_notification_summary(payload)
        if summary:
            to_write[LABEL_SUMMARY] = summary

    if to_write:
        set_labels_fn(tid, to_write)
    if llm_job:
        spawn_refiner_fn(llm_job)
    return to_write


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(add_help=False)
    parser.add_argument("--event", default=None)
    parser.add_argument("--refine-worker", action="store_true")
    args, _ = parser.parse_known_args(argv)

    if args.refine_worker:
        raw_job = os.environ.get("HCTUI_REFINE_JOB", "")
        if raw_job:
            try:
                job = json.loads(raw_job)
                if isinstance(job, dict):
                    run_refine_worker(job)
            except Exception:
                pass
        return 0

    try:
        raw_stdin = sys.stdin.read()
        payload = json.loads(raw_stdin) if raw_stdin.strip() else {}
        if isinstance(payload, dict):
            handle_hook(payload, event_override=args.event)
    except Exception:
        # Never block or fail Claude Code on hook error.
        return 0
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
