#!/usr/bin/env python3
"""Scripted Codex app-server and ACP peers for context and input assertions."""
import hashlib
import json
import os
from pathlib import Path
import sys
import time
from uuid import uuid4


readme_scene = os.environ.get("HUGGLER_README_SCREENSHOT") == "1"
readme_active_prompt = "Implement the retry policy and run the delivery tests."
readme_attention_prompt = "Replay the failed invoice events."
readme_side_question = "Does each attempt have its own timeout?"
readme_responses = {
    "Review how webhook deliveries are sent.": (
        "The dispatcher sends each event once and records the outcome. "
        "I'll keep the retry policy separate so signing and delivery stay independent."
    ),
    "Which failures should we retry?": (
        "Retry **429** and **503** responses. The next attempt should keep the original delivery ID. "
        "Other 4xx responses are permanent failures."
    ),
    "What should the tests cover?": (
        "Cover rate limits, temporary outages, and a permanent client error. The first two cases "
        "should schedule a retry. The last should report a failure immediately."
    ),
    "What should readers know about retry behavior?": (
        "The webhook docs should list retryable responses so integrators know when to expect "
        "another attempt. Keep permanent failures visible in the delivery log."
    ),
    readme_side_question: (
        "Yes. Each attempt has its own **5-second timeout**. "
        "A timeout is retryable, and the next attempt keeps the same delivery ID."
    ),
}


if sys.argv[1:] == ["auth", "status", "--json"]:
    print(json.dumps({"loggedIn": True}))
    sys.exit(0)

if sys.argv[1:3] == ["mcp", "login"]:
    Path("mcp-login.json").write_text(json.dumps(sys.argv[1:]))
    print("Fixture MCP login completed", flush=True)
    sys.exit(0)


def emit(**frame):
    if acp:
        frame["jsonrpc"] = "2.0"
    print(json.dumps(frame), flush=True)


def config_revision(config):
    return hashlib.sha256(json.dumps(config, sort_keys=True).encode()).hexdigest()


def completed():
    text = "reply " + prompt[-30:]
    if readme_scene:
        if readme_side_question in prompt:
            text = readme_responses[readme_side_question]
        else:
            text = readme_responses.get(prompt, text)
    if prompt in ("First question", "Explain the result and point out how to verify it."):
        assert "Ground each suggestion in the current task" in developer_instructions
        assert "Omit the block when no action fits." in developer_instructions
        deltas = [
            text + "\n\n<follow_",
            "ups>\n<follow_up><label>Explain result</label>"
            "<prompt>Explain the result and point out how to verify it.</prompt></follow_up>\n",
            "<follow_up><label>Review changes</label><prompt>Review the changes for regressions.</prompt></follow_up>\n"
            "<follow_up><label>Run tests</label><prompt>Run the tests &amp; summarize failures.</prompt></follow_up>\n"
            "</follow_ups>",
        ]
        for delta in deltas:
            emit(method="item/agentMessage/delta", params={"threadId": session, "turnId": turn, "delta": delta})
        if prompt == "First question":
            time.sleep(1)
        text = "".join(deltas)
    emit(method="item/completed", params={"threadId": session, "turnId": turn,
         "item": {"type": "agentMessage", "text": text}})
    emit(method="turn/completed", params={"threadId": session, "turn": {"id": turn, "status": "completed"}})


acp = "app-server" not in sys.argv
alternate_mcp = "--alternate-mcp-fixture" in sys.argv
for line in sys.stdin:
    frame = json.loads(line)
    method = frame.get("method")
    params = frame.get("params", {})
    log = "alternate-mcp-frames.ndjson" if alternate_mcp else "frames.ndjson"
    with Path(log).open("a") as out:
        print(json.dumps(frame), file=out)
    if method == "initialize" and Path("fail-before-prompt").exists():
        sys.exit(1)
    if not method:
        if frame["id"] == "approve":
            assert frame["result"]["decision"] in ("accept", "decline")
            continue
        assert frame["id"] == "ask"
        if prompt == "command output":
            emit(method="item/completed", params={"threadId": session, "turnId": turn, "item": {
                "type": "commandExecution", "id": "build", "aggregatedOutput": "final report"}})
            for item in [
                {"type": "contextCompaction", "id": "compact"},
                {"type": "mcpToolCall", "id": "lookup", "server": "docs", "tool": "lookup",
                 "status": "failed", "error": {"message": "Document unavailable"}},
                {"type": "agentMessage", "id": "progress", "phase": "commentary", "text": "Checking the report."},
            ]:
                emit(method="item/completed", params={"threadId": session, "turnId": turn, "item": item})
        completed()
        continue
    if "id" not in frame:
        continue
    result = {}
    if method == "model/list" and not acp:
        models = [] if Path("empty-model-list").exists() else ["fixture-fast", "fixture-deep"]
        result = {"data": [{
            "id": model,
            "displayName": "Fixture Deep" if model == "fixture-deep" else "Fixture Fast",
            "isDefault": model == "fixture-fast",
            "defaultReasoningEffort": "medium",
            "supportedReasoningEfforts": [{"reasoningEffort": "medium"}, {"reasoningEffort": "high"}],
            **({"serviceTiers": [{"id": "priority", "name": "Fast"}]} if model == "fixture-deep" else {}),
        } for model in models]}
    elif method == "config/read" and params.get("includeLayers") and "cwd" in params:
        cwd = Path(params["cwd"])
        assert cwd == Path.cwd()
        target = cwd / ".codex" / "config.toml"
        user = {"type": "user"}
        if alternate_mcp:
            user["profile"] = "alternate"
        project = {"type": "project", "dotCodexFolder": str(target.parent)}
        flags = {"type": "sessionFlags"}
        server = {"url": "https://example.org/docs", "enabled": True}
        layers = [{"name": user, "version": "user", "config": {"mcp_servers": {"docs": dict(server)}}}]
        enabled_origin = user

        if target.parent.is_dir():
            text = target.read_text() if target.is_file() else ""
            # The fixture writes just one setting through Huggler.
            enabled = next((line for line in text.splitlines() if line.startswith("enabled = ")), None)
            override = None if enabled is None else enabled == "enabled = true"
            config = {} if override is None else {"mcp_servers": {"docs": {"enabled": override}}}
            layer = {"name": project, "version": config_revision(text), "config": config}
            if (cwd / "mcp-inactive").exists():
                layer["disabledReason"] = "Fixture project is inactive"
            else:
                if override is not None:
                    server["enabled"], enabled_origin = override, project
            layers.append(layer)
        if (cwd / "mcp-managed").exists():
            server["enabled"], enabled_origin = True, flags
            layers.append({"name": flags, "version": "flags",
                           "config": {"mcp_servers": {"docs": {"enabled": True}}}})
        marker = cwd / "mcp-stale-once"
        if marker.exists():
            marker.unlink()
            layers[0]["version"] = "stale user version"
        result = {
            "config": {"mcp_servers": {"docs": server}},
            "origins": {"mcp_servers.docs.url": {"name": user},
                        "mcp_servers.docs.enabled": {"name": enabled_origin}},
            "layers": layers,
        }
    elif method == "config/read" and params.get("includeLayers"):
        assert params == {"includeLayers": True}
        path = Path("mcp-settings-fixture.json")
        config = json.loads(path.read_text()) if path.is_file() else {}
        result = {"layers": [
            {"name": {"type": "system"}, "config": {
                "mcp_servers": {"managed": {"url": "https://example.org/managed"}}
            }},
            {"name": {"type": "user", "profile": None},
             "config": config, "version": config_revision(config)},
        ]}
    elif method == "config/batchWrite":
        path = Path("mcp-settings-fixture.json")
        config = json.loads(path.read_text()) if path.is_file() else {}
        if params["expectedVersion"] != config_revision(config):
            emit(id=frame["id"], error={"code": -32600, "data": {
                "config_write_error_code": "configVersionConflict"
            }})
            continue
        assert "filePath" not in params
        servers = config.setdefault("mcp_servers", {})
        for edit in params["edits"]:
            assert edit["mergeStrategy"] == "replace"
            section, _, key_path = edit["keyPath"].partition(".")
            assert section == "mcp_servers"
            name, end = json.JSONDecoder().raw_decode(key_path)
            key = key_path[end:].removeprefix(".")
            value = edit["value"]
            if key:
                servers[name][key] = value
            elif value is None:
                del servers[name]
            else:
                assert name not in servers
                servers[name] = value
        path.write_text(json.dumps(config))
        status = "okOverridden" if Path("mcp-settings-overridden").exists() else "ok"
        result = {"status": status, "version": config_revision(config)}
    elif method == "config/read" and Path("codex-fixture-config.json").exists():
        result = {"config": json.loads(Path("codex-fixture-config.json").read_text())}
    elif method == "skills/list" and not acp:
        assert params["cwds"] == [str(Path.cwd())]
        if Path("skill-list-unavailable").exists():
            emit(id=frame["id"], error={"code": -32601, "message": "unsupported"})
            continue
        result = {"data": [
            {"cwd": str(Path.cwd().parent), "skills": [
                {"name": "other-checkout", "enabled": True, "path": "/other/SKILL.md"},
            ]},
            {"cwd": str(Path.cwd()), "skills": [
                {"name": "build-guide", "enabled": True, "path": str(Path.cwd() / "build" / "SKILL.md"),
                 "shortDescription": "Build the workspace"},
                {"name": "lint.guide", "enabled": True, "path": str(Path.cwd() / "lint (local)" / "SKILL.md"),
                 "interface": {"shortDescription": "Run the linter"}},
                {"name": "disabled-guide", "enabled": False, "path": "/disabled/SKILL.md"},
                {"name": "shared-skill", "enabled": True, "path": str(Path.cwd() / "repo" / "SKILL.md"),
                 "scope": "repo"},
                {"name": "shared-skill", "enabled": True, "path": str(Path.cwd() / "user skills" / "SKILL.md"),
                 "scope": "user"},
            ]},
        ]}
    elif method == "initialize" and acp:
        result = {"protocolVersion": 1, "agentCapabilities": {"loadSession": True}}
        if Path("acp-vision").exists():
            result["agentCapabilities"]["promptCapabilities"] = {"image": True}
    elif method == "mcpServerStatus/list" and not acp:
        assert ephemeral and params["threadId"] == session
        assert params["detail"] == "toolsAndAuthOnly"
        if Path("mcp-status-unavailable").exists():
            emit(id=frame["id"], error={"code": -32601, "message": "unsupported"})
            continue
        if params.get("cursor") is None:
            if Path("mcp-status-delay").exists():
                time.sleep(2)
            result = {"nextCursor": "second-page", "data": [
                {"name": "Workspace Tools", "runtimeStatus": "connected",
                 "tools": {"search": {}, "read": {}, "summarize": {}}},
                {"name": "Notes", "runtimeStatus": "failed", "authStatus": "notLoggedIn", "tools": {}},
                {"name": "Reports", "runtimeStatus": "disabled", "tools": {}},
            ]}
        else:
            assert params["cursor"] == "second-page"
            result = {"data": [
                {"name": "Calendar", "toolsError": "MCP startup failed", "tools": {}},
                {"name": "Archive", "serverInfo": {"name": "Archive", "version": "1"}, "tools": {}},
                {"name": "Reference", "authStatus": "notLoggedIn", "tools": {"find": {}}},
            ]}
    elif method in ("thread/start", "session/new", "thread/resume", "session/load", "thread/fork"):
        ephemeral = params.get("ephemeral", False)
        developer_instructions = (
            params.get("_meta", {}).get("systemPrompt", {}).get("append", "")
            if acp else params.get("developerInstructions", "")
        )
        if ephemeral:
            assert params["cwd"] == str(Path.cwd())
        session = str(uuid4()) if method in ("thread/fork", "thread/start", "session/new") else params.get("threadId", params.get("sessionId"))
        result = {"sessionId": session} if acp else {"thread": {"id": session}}
        if method == "session/load" and session == "archived":
            if Path("removed").exists():
                emit(id=frame["id"], error={"code": -32602, "message": "unknown session"})
                continue
            for role, text in [("user", "old question"), ("agent", "old "), ("agent", "answer")]:
                emit(method="session/update", params={"sessionId": session, "update": {
                    "sessionUpdate": role + "_message_chunk", "content": {"type": "text", "text": text}}})
            if Path("changed").exists():
                emit(method="session/update", params={"sessionId": session, "update": {
                    "sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": " changed"}}})
        if method == "thread/fork":
            boundary = "wrong" if Path("bad-boundary").exists() else params["lastTurnId"]
            result["thread"].update(forkedFromId=params["threadId"], turns=[])
    elif method == "thread/turns/list":
        assert params["threadId"] == session and params["limit"] == 1
        result = {"data": [{"id": boundary}], "nextCursor": None}
    elif method == "session/prompt":
        prompt = params["prompt"][0]["text"]
        if prompt == "trace ACP tools":
            for call in [
                {"sessionUpdate": "tool_call", "toolCallId": "weather", "title": "Checking the forecast",
                 "kind": "execute", "status": "in_progress",
                 "_meta": {"claudeCode": {"toolName": "mcp__weather__get_weather"}}},
                {"sessionUpdate": "tool_call_update", "toolCallId": "weather", "title": "Checking the forecast",
                 "kind": "execute", "status": "completed"},
                {"sessionUpdate": "tool_call_update", "toolCallId": "weather", "rawOutput": {"temperature": 12}},
                {"sessionUpdate": "tool_call", "toolCallId": "navigation", "title": "MCP Tool navigate_page",
                 "kind": "execute", "status": "completed",
                 "rawInput": {"ServerName": "browser", "ToolName": "navigate_page", "Arguments": {}}},
                {"sessionUpdate": "tool_call", "toolCallId": "standard", "title": "Search the checkout",
                 "kind": "search", "status": "completed",
                 "content": [{"type": "content", "content": {"type": "text", "text": "Found README.md"}}]},
            ]:
                emit(method="session/update", params={"sessionId": session, "update": call})
        reply = "portable reply"
        if prompt == "First Claude question":
            assert "Omit the block when no action fits." in developer_instructions
            reply += ("\n\n<follow_ups>\n<follow_up><label>Explain result</label>"
                      "<prompt>Explain the Claude result in detail.</prompt></follow_up>\n</follow_ups>")
        emit(method="session/update", params={"sessionId": session, "update": {"sessionUpdate": "agent_message_chunk",
             "content": {"type": "text", "text": reply}}})
        result = {"stopReason": "end_turn"}
    elif method == "thread/sample":
        raise AssertionError("Bear must receive suggestions in the final reply")
    elif method == "turn/steer":
        assert params["threadId"] == session and params["expectedTurnId"] == turn
        text = params["input"][0]["text"]
        if text == "reject":
            emit(id=frame["id"], error={"code": -32602, "message": "turn refused"})
            continue
        if text == "finish before ack":
            completed()
            continue
        if prompt == "stash while running" and text == "request input":
            emit(id="ask", method="item/tool/requestUserInput", params={
                "threadId": session, "turnId": turn, "questions": [{"id": "one"}]})
        if text == "drop":
            sys.exit(0)
        result = {"turnId": turn}
    elif method == "turn/start":
        prompt = params["input"][0]["text"]
        turn = str(uuid4())
        result = {"turn": {"id": turn}}
        if os.environ.get("HUGGLER_SCREENSHOT_CODEX_FIXTURE") and not ephemeral:
            rollout = Path(os.environ["CODEX_HOME"]) / "sessions/2026/01/01" / (
                f"rollout-2026-01-01T00-00-00-{session}.jsonl"
            )
            rollout.parent.mkdir(parents=True, exist_ok=True)
            with rollout.open("a") as stream:
                tokens = 32000 if prompt == "command output" else 12800
                print(json.dumps({"type": "event_msg", "payload": {
                    "type": "token_count", "info": {
                        "last_token_usage": {"total_tokens": tokens},
                        "total_token_usage": {"total_tokens": 52000},
                        "model_context_window": 128000,
                    },
                }}), file=stream)
        if prompt == "command output":
            emit(method="item/started", params={"threadId": session, "turnId": turn, "item": {
                "type": "commandExecution", "id": "build", "command": "make check", "status": "inProgress"}})
            emit(method="item/started", params={"threadId": session, "turnId": turn, "item": {
                "type": "mcpToolCall", "id": "lookup", "server": "docs", "tool": "lookup",
                "status": "inProgress", "arguments": {"query": "build report"}}})
            for target, item, delta in [(turn, "build", "prefix" + "界" * 20000 + "end"),
                                        ("prior", "foreign", "wrong")]:
                emit(method="item/commandExecution/outputDelta", params={
                    "threadId": session, "turnId": target, "itemId": item, "delta": delta})
    emit(id=frame["id"], result=result)
    if method == "turn/start":
        if readme_scene and prompt == readme_attention_prompt:
            emit(id="approve", method="item/commandExecution/requestApproval", params={
                "threadId": session, "turnId": turn, "command": "python3 scripts/replay_invoices.py",
                "availableDecisions": ["accept", "decline"]})
            continue
        if readme_scene and prompt == readme_active_prompt:
            emit(method="item/completed", params={"threadId": session, "turnId": turn, "item": {
                "type": "agentMessage", "id": "progress", "phase": "commentary",
                "text": "The retry policy is in place. I'm checking that a repeat attempt keeps the same delivery ID.",
            }})
            emit(method="item/started", params={"threadId": session, "turnId": turn, "item": {
                "type": "commandExecution", "id": "tests", "command": "python3 -m unittest discover -s tests",
                "status": "inProgress",
            }})
            continue
        if (params.get("outputSchema") or {}).get("required") == ["title"]:
            assert ephemeral
            assert json.loads(prompt)["conversation"] == "Please investigate why the upload stalls."
            emit(method="item/completed", params={"threadId": session, "turnId": turn,
                 "item": {"type": "agentMessage", "text": json.dumps({"title": "Upload stall investigation"})}})
            emit(method="turn/completed", params={"threadId": session, "turn": {"id": turn, "status": "completed"}})
            continue
        if prompt == "callbacks":
            emit(id="approve", method="item/commandExecution/requestApproval", params={
                "threadId": session, "turnId": turn, "command": "make check",
                "availableDecisions": ["accept", "decline"]})
        if prompt.startswith("quota "):
            window = prompt.split()[1]
            if window != "unknown":
                reset = int(time.time()) + (2 if window == "soon" else -30)
                emit(method="account/rateLimits/updated", params={"rateLimits": {"limitId": "codex",
                     "primary": {"usedPercent": 100, "resetsAt": reset}}})
            emit(method="turn/completed", params={"threadId": session, "turn": {"id": turn, "status": "failed",
                 "error": {"message": "Quota exhausted", "codexErrorInfo": "usageLimitExceeded"}}})
        elif prompt in ("ask", "ask one question", "callbacks", "command output"):
            questions = [{"id": "one"}]
            if prompt != "ask one question":
                questions.append({"id": "two"})
            emit(id="ask", method="item/tool/requestUserInput", params={"threadId": session, "turnId": turn,
                 "questions": questions})
        elif prompt != "stash while running":
            completed()
