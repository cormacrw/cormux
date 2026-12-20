#!/usr/bin/env python3
"""Stand-in for `agy acp`, for the Antigravity adapter's tests. What a turn does is picked by the
first word of its prompt."""

import json
import sys
import urllib.request

session = "sess-1"
config = {"model": "gemini-default", "thought_level": "high"}
servers = []
brief = ""
# The prompt request a turn is still to answer, and what the turn waits on.
pending = None
waiting = None
requests = 0


def emit(obj):
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", **obj}) + "\n")
    sys.stdout.flush()


def update(body):
    emit({"method": "session/update", "params": {"sessionId": session, "update": body}})


def say(text, message="m1"):
    for word in text.split(" "):
        chunk = {"type": "text", "text": word + " "}
        update({"sessionUpdate": "agent_message_chunk", "content": chunk, "messageId": message})


def finish(reason="end_turn"):
    global pending, waiting
    update({"sessionUpdate": "usage_update", "used": 11734, "size": 1048576})
    emit({"id": pending, "result": {"stopReason": reason}})
    pending = None
    waiting = None


def options():
    return [
        {"id": key, "currentValue": value, "options": []} for key, value in config.items()
    ]


def ask(call):
    global requests
    requests += 1
    update({**call, "sessionUpdate": "tool_call", "status": "in_progress"})
    update({**call, "sessionUpdate": "tool_call_update", "status": "pending"})
    choices = [
        {"optionId": "allow", "name": "Allow", "kind": "allow_once"},
        {"optionId": "deny", "name": "Deny", "kind": "reject_once"},
    ]
    params = {"sessionId": session, "toolCall": {**call, "status": "pending"}, "options": choices}
    emit({"id": str(requests), "method": "session/request_permission", "params": params})


COMMAND = {
    "toolCallId": "call-1",
    "name": "run_command",
    "kind": "execute",
    "title": "ls -la",
    "rawInput": {"CommandLine": "ls -la", "toolSummary": "List the files"},
}


def mcp_call(tool):
    return {
        "toolCallId": "call-2",
        "name": "call_mcp_tool",
        "kind": "execute",
        "title": f"MCP Tool {tool}",
        "rawInput": {"Arguments": {"id": "t9"}, "ServerName": "cormux", "ToolName": tool},
    }


def call_host(tool):
    body = {"jsonrpc": "2.0", "id": 7, "method": "tools/call",
            "params": {"name": tool, "arguments": {"id": "t9"}}}
    request = urllib.request.Request(
        servers[0]["url"], data=json.dumps(body).encode(),
        headers={"Content-Type": "application/json"},
    )
    with urllib.request.urlopen(request, timeout=10) as response:
        return json.loads(response.read())["result"]["content"][0]["text"]


def start_turn(request, text):
    global pending, waiting
    if waiting == "slow":
        # A prompt sent mid-turn joins it: the earlier request is answered at once.
        emit({"id": pending, "result": {"stopReason": "end_turn"}})
        pending = request
        say(f"joined: {text}")
        finish()
        return
    pending = request
    word = text.split(" ")[0]
    if word == "run":
        ask(COMMAND)
        waiting = "command"
    elif word == "tool":
        waiting = text.split(" ")[1]
        ask(mcp_call(waiting))
    elif word == "slow":
        waiting = "slow"
    elif word == "settings":
        say(f"model={config['model']} effort={config['thought_level']}")
        finish()
    elif word == "brief":
        say(f"brief={brief} servers={','.join(server['name'] for server in servers)}")
        finish()
    elif word == "refuse":
        finish("refusal")
    else:
        update({"sessionUpdate": "agent_thought_chunk",
                "content": {"type": "text", "text": "thinking"}, "messageId": "m1"})
        say(f"echo: {text}")
        finish()


for raw in sys.stdin:
    line = raw.strip()
    if not line:
        continue
    msg = json.loads(line)
    method = msg.get("method")
    params = msg.get("params") or {}
    if method == "initialize":
        emit({"id": msg["id"], "result": {"protocolVersion": 1}})
    elif method == "session/new":
        servers = params.get("mcpServers") or []
        brief = params["_meta"]["antigravity"]["systemPrompt"]["append"]
        emit({"id": msg["id"], "result": {"sessionId": session, "configOptions": options()}})
    elif method == "session/resume":
        if params["sessionId"] == "missing":
            emit({"id": msg["id"], "error": {"code": -32002, "message": "Session not found"}})
        elif params["sessionId"] == "signed-out":
            emit({"id": msg["id"], "error": {"code": -32000, "message": "Authentication required"}})
        else:
            session = params["sessionId"]
            servers = params.get("mcpServers") or []
            emit({"id": msg["id"], "result": {"sessionId": session, "configOptions": options()}})
    elif method == "session/set_config_option":
        if params["value"] == "bogus":
            emit({"id": msg["id"], "error": {"code": -32602, "message": "not offered"}})
        else:
            config[params["configId"]] = params["value"]
            emit({"id": msg["id"], "result": {"configOptions": options()}})
    elif method == "session/prompt":
        start_turn(msg["id"], params["prompt"][0]["text"])
    elif method == "session/cancel":
        if pending is not None:
            finish("cancelled")
    elif method is None and "result" in msg:
        outcome = msg["result"]["outcome"]
        if outcome["outcome"] == "cancelled":
            continue
        allowed = outcome["optionId"] == "allow"
        if waiting == "command":
            done = {**COMMAND, "sessionUpdate": "tool_call_update",
                    "status": "completed" if allowed else "failed"}
            if allowed:
                done["rawOutput"] = {"output": "a.txt\n", "exit_code": 0}
            update(done)
            say("ran it" if allowed else "denied")
            finish()
        elif waiting:
            said = call_host(waiting) if allowed else "denied"
            update({**mcp_call(waiting), "sessionUpdate": "tool_call_update",
                    "status": "completed" if allowed else "failed"})
            say(f"tool said: {said}")
            finish()
