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

def finish_child(thread, turn, text):
    emit(method="item/completed", params={
        "threadId": thread, "turnId": turn,
        "item": {"id": f"{thread}-reply", "type": "agentMessage", "phase": "final_answer",
                 "text": text},
    })
    emit(method="turn/completed", params={
        "threadId": thread, "turn": {"id": turn, "status": "completed"},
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
    if os.environ.get("HUGGLER_SCROLL_FIXTURE") == "1":
        paragraphs = ["\n\n".join(f"Streaming paragraph {i}." for i in range(20)),
                      "\n\nStill streaming." * 6]
        for delta in paragraphs:
            emit(method="item/agentMessage/delta", params={
                "threadId": session, "turnId": turn, "itemId": "reply", "delta": delta,
            })
            time.sleep(3)
        complete("reply", "agentMessage", phase="final_answer",
                 text="".join(paragraphs) + "\n\nThe response is complete." * 6)
        emit(method="turn/completed", params={"threadId": session, "turn": {"id": turn, "status": "completed"}})
        continue
    if os.environ.get("HUGGLER_BACKGROUND_FIXTURE") == "1":
        child = "background-child"
        child_turn = "background-review"
        complete("spawn", "subAgentActivity", kind="started",
                 agentThreadId=child, agentPath="/root/reviewer")
        emit(method="turn/started", params={"threadId": child, "turn": {"id": child_turn}})
        time.sleep(1)
        complete("spawn-checker", "subAgentActivity", kind="started",
                 agentThreadId="background-checker", agentPath="/root/checker")
        emit(method="turn/started", params={"threadId": "background-checker", "turn": {"id": "check"}})
        finish_child("background-checker", "check", "I checked the fixtures.")
        complete("reply", "agentMessage", phase="final_answer", text="The review is delegated.")
        emit(method="turn/completed", params={"threadId": session, "turn": {"id": turn, "status": "completed"}})
        time.sleep(5)
        finish_child(child, child_turn, "I reviewed the changes. The new workflow passes.")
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
