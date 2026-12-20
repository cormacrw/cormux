#!/usr/bin/env python3
"""Stand-in for `codex app-server`, for the Codex adapter's tests. What a turn does is picked by
the first word of its prompt."""

import json
import sys

THREAD = "thr-1"
turns = 0
# The running turn, and what it waits on: a steer, an interrupt, or an answer from the host.
active = None
waiting = None
requests = 0


def emit(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()


def notify(method, params):
    emit({"method": method, "params": {"threadId": THREAD, **params}})


def ask(method, params):
    global requests
    requests += 1
    emit({"id": f"srv-{requests}", "method": method, "params": {"threadId": THREAD, **params}})


def say(text, item="msg"):
    notify("item/started", {"item": {"type": "agentMessage", "id": item, "text": ""}})
    for word in text.split(" "):
        notify("item/agentMessage/delta", {"itemId": item, "delta": word + " "})
    notify("item/completed", {"item": {"type": "agentMessage", "id": item, "text": text}})


def complete(status="completed", error=None):
    global active, waiting
    notify(
        "thread/tokenUsage/updated",
        {"tokenUsage": {"last": {"totalTokens": 1200}, "modelContextWindow": 258400}},
    )
    notify("turn/completed", {"turn": {"id": active, "status": status, "error": error}})
    active = None
    waiting = None


def command_item(status, exit_code=None):
    return {
        "type": "commandExecution",
        "id": "cmd-1",
        "command": "/bin/zsh -lc 'ls -la'",
        "commandActions": [{"type": "unknown", "command": "ls -la"}],
        "status": status,
        "exitCode": exit_code,
        "aggregatedOutput": "a.txt\n" if exit_code == 0 else None,
    }


def start_turn(params):
    global active, waiting, turns
    turns += 1
    active = f"turn-{turns}"
    text = params["input"][0]["text"]
    word = text.split(" ")[0]
    notify("turn/started", {"turn": {"id": active, "status": "inProgress"}})
    if word == "run":
        notify("item/started", {"item": command_item("inProgress")})
        ask(
            "item/commandExecution/requestApproval",
            {"itemId": "cmd-1", "command": "/bin/zsh -lc 'ls -la'"},
        )
        waiting = "approval"
    elif word == "tool":
        tool = text.split(" ")[1]
        item = {"type": "dynamicToolCall", "id": "call-1", "tool": tool, "status": "inProgress"}
        notify("item/started", {"item": item})
        ask("item/tool/call", {"callId": "call-1", "tool": tool, "arguments": {"id": "t9"}})
        waiting = "tool"
    elif word in ("slow", "racy"):
        waiting = word
    elif word == "fail":
        complete("failed", {"message": "You've hit your usage limit.", "additionalDetails": None})
    elif word == "settings":
        say(f"model={params.get('model')} effort={params.get('effort')}")
        complete()
    else:
        say(f"echo: {text}")
        complete()


for raw in sys.stdin:
    line = raw.strip()
    if not line:
        continue
    msg = json.loads(line)
    method = msg.get("method")
    params = msg.get("params") or {}
    if method == "initialize":
        emit({"id": msg["id"], "result": {"userAgent": "mock"}})
    elif method == "model/list":
        models = [
            {"id": "gpt-big", "displayName": "GPT Big", "isDefault": True, "hidden": False,
             "defaultReasoningEffort": "medium"},
            {"id": "gpt-small", "displayName": "GPT Small", "isDefault": False, "hidden": False,
             "defaultReasoningEffort": "low"},
            {"id": "gpt-secret", "displayName": "GPT Secret", "isDefault": False, "hidden": True,
             "defaultReasoningEffort": "low"},
        ]
        emit({"id": msg["id"], "result": {"data": models, "nextCursor": None}})
    elif method == "thread/start":
        tools = [tool["name"] for tool in params.get("dynamicTools") or []]
        sys.stderr.write(f"tools={','.join(tools)}\n")
        emit({"id": msg["id"], "result": {"thread": {"id": THREAD}, "model": "gpt-big"}})
    elif method == "thread/resume":
        if params["threadId"] == "missing":
            error = {"code": -32600, "message": "no rollout found for thread id missing"}
            emit({"id": msg["id"], "error": error})
        else:
            THREAD = params["threadId"]
            emit({"id": msg["id"], "result": {"thread": {"id": THREAD}}})
    elif method == "turn/start":
        emit({"id": msg["id"], "result": {"turn": {"id": f"turn-{turns + 1}"}}})
        start_turn(params)
    elif method == "turn/steer":
        text = params["input"][0]["text"]
        if waiting == "racy":
            # The turn ends just as the prompt arrives, so it misses it.
            complete()
            error = {"code": -32600, "message": "no active turn to steer"}
            emit({"id": msg["id"], "error": error})
        elif active and params["expectedTurnId"] == active:
            emit({"id": msg["id"], "result": {"turnId": active}})
            say(f"steered: {text}")
            complete()
        else:
            error = {"code": -32600, "message": "no active turn to steer"}
            emit({"id": msg["id"], "error": error})
    elif method == "turn/interrupt":
        emit({"id": msg["id"], "result": {}})
        if active:
            complete("interrupted")
    elif method is None and "result" in msg:
        result = msg["result"]
        if waiting == "approval":
            if result["decision"] == "accept":
                notify("item/completed", {"item": command_item("completed", 0)})
                say("ran it")
            else:
                notify("item/completed", {"item": command_item("declined")})
                say("declined")
            complete()
        elif waiting == "tool":
            text = result["contentItems"][0]["text"]
            item = {"type": "dynamicToolCall", "id": "call-1", "tool": "t",
                    "status": "completed", "success": result["success"]}
            notify("item/completed", {"item": item})
            say(f"tool said: {text} ok={result['success']}")
            complete()
