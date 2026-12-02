#!/usr/bin/env python3
"""Script a mixed transcript over Codex app-server stdio."""
import json
import os
import sys
import time

assert sys.argv[1:] == ["app-server"]
session = "transcript-fixture"
turn = "review"

def emit(**frame):
    print(json.dumps(frame), flush=True)

def complete(item_id, item_type, **fields):
    emit(method="item/completed", params={
        "threadId": session, "turnId": turn,
        "item": {"id": item_id, "type": item_type, **fields},
    })

for line in sys.stdin:
    frame = json.loads(line)
    if "id" not in frame:
        continue
    method = frame.get("method")
    if method in ("thread/start", "thread/resume"):
        result = {"thread": {"id": session}}
    elif method == "model/list":
        result = {"data": []}
    elif method == "turn/start":
        result = {"turn": {"id": turn}}
    else:
        result = {}
    emit(id=frame["id"], result=result)
    if method != "turn/start":
        continue
    if os.environ.get("HUGGLER_BACKGROUND_FIXTURE") == "1":
        child = "background-child"
        child_turn = "background-review"
        complete("spawn", "subAgentActivity", kind="started",
                 agentThreadId=child, agentPath="/root/reviewer")
        emit(method="turn/started", params={"threadId": child, "turn": {"id": child_turn}})
        complete("spawn-checker", "subAgentActivity", kind="started",
                 agentThreadId="background-checker", agentPath="/root/checker")
        emit(method="turn/started", params={"threadId": "background-checker", "turn": {"id": "check"}})
        emit(method="item/completed", params={
            "threadId": "background-checker", "turnId": "check",
            "item": {"id": "check-reply", "type": "agentMessage", "phase": "final_answer",
                     "text": "I checked the fixtures."},
        })
        emit(method="turn/completed", params={
            "threadId": "background-checker", "turn": {"id": "check", "status": "completed"},
        })
        complete("reply", "agentMessage", phase="final_answer", text="The review is delegated.")
        emit(method="turn/completed", params={"threadId": session, "turn": {"id": turn, "status": "completed"}})
        time.sleep(3)
        emit(method="item/completed", params={
            "threadId": child, "turnId": child_turn,
            "item": {"id": "child-reply", "type": "agentMessage", "phase": "final_answer",
                     "text": "I reviewed the changes. The new workflow passes."},
        })
        emit(method="turn/completed", params={
            "threadId": child, "turn": {"id": child_turn, "status": "completed"},
        })
        continue
    if os.environ.get("HUGGLER_TRACE_LIST_FIXTURE") == "1":
        for index in range(55):
            command = ("/bin/zsh -lc 'python3 " + "x" * 512 + "'"
                       if index == 0 else f"fixture command {index}")
            complete(f"trace-{index}", "commandExecution", command=command,
                     status="completed", aggregatedOutput=f"Trace result {index}")
        complete("reply", "agentMessage", phase="final_answer", text="Recorded 55 tool calls.")
        emit(method="turn/completed", params={"threadId": session, "turn": {"id": turn, "status": "completed"}})
        continue
    complete("intro", "agentMessage", phase="commentary",
             text="I’ll start with the conversation layout.")
    complete("comment", "agentMessage", phase="commentary",
             text="I’ll check the transcript layout and run the native workflow checks.")
    complete("command", "commandExecution", command="/bin/zsh -lc 'cargo test --locked --test context'",
             status="completed", aggregatedOutput="All 12 checks passed.")
    complete("lookup", "mcpToolCall", server="docs", tool="lookup", status="failed",
             arguments={"query": "Review notes"}, error={"message": "No matching document"})
    time.sleep(8)
    complete("compact", "contextCompaction")
    complete("patch", "fileChange", status="completed", changes=[{"path": "src/conversation.rs", "kind": {"type": "update"}}])
    complete("reply", "agentMessage", phase="final_answer",
             text="## Review summary\n\nThe transcript keeps the focus on the conversation. Tool activity "
                  "is grouped by turn, and attachments open inline.\n\n"
                  "- The native workflow checks passed.\n"
                  "- Saved command output is available after reopening.")
    emit(method="turn/completed", params={"threadId": session, "turn": {"id": turn, "status": "completed"}})
