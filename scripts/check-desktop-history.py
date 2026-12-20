#!/usr/bin/env python3
"""Page through a long local conversation in a macOS qualification window."""
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile

from desktop_check import ROOT, launch_thread, run_window, send_message


def check_streaming_scroll(executable, checkout, env):
    state = checkout / "streaming-scroll-state"
    name = "Streaming scroll"
    prompt = "Write a long response"
    first_chunk = "\n\n".join(f"Streaming paragraph {i}." for i in range(20))
    env = dict(env, HUGGLER_SCROLL_FIXTURE="1",
               HUGGLER_CODEX=str(ROOT / "tests/fixtures/desktop-transcript-peer.py"))
    run_window(executable, state, [
        {"resize": [1000, 640]},
        *launch_thread(checkout, name, current=True),
        *send_message(prompt),
        {"see": f"writing/{first_chunk}"},
        {"absent": "Scroll to end"},
        {"click": f"writing/{first_chunk}"},
        {"key": "home"},
        {"in_upper_half": f"You/{prompt}"},
        {"see": "Scroll to end"},
        {"contains": "Still streaming."},
        {"in_upper_half": f"You/{prompt}"},
        {"see": "Scroll to end"},
        {"key": "end"},
        {"absent": "Scroll to end"},
        {"resize": [1000, 540]},
        {"absent": "Scroll to end"},
        {"contains": "The response is complete."},
        {"absent": "Scroll to end"},
    ], env)


def check_turn_rail(executable, checkout, env):
    state = checkout / "turn-rail-state"
    run_window(executable, state, launch_thread(checkout, "Turn navigation"), env)
    with sqlite3.connect(state / "huggler.sqlite3") as db:
        thread, = db.execute("SELECT id FROM thread").fetchone()
        for turn in range(1, 5):
            run = f"rail-{turn}"
            db.execute("INSERT INTO run(id,thread_id,status,ordinal) VALUES(?,?,'completed',?)",
                       (run, thread, turn))
            answer = f"## Response {turn}\n\nStart with the **upload handler**.\n\n" + "\n\n".join(
                f"Step {step}. Check the selected files and report which upload succeeded."
                for step in range(1, 14)
            )
            db.executemany("INSERT INTO message(id,run_id,role,text) VALUES(?,?,?,?)", [
                (f"{run}-question", run, "user", f"How should we handle upload {turn}?"),
                (f"{run}-answer", run, "assistant", answer),
            ])
        db.executemany("INSERT INTO run_activity(run_id,item_id,item,sequence) VALUES('rail-1',?,?,?)", [
            (f"record-{i}", json.dumps({
                "id": f"record-{i}",
                "kind": "commentary" if i == 0 else "tool",
                "title": "Checking upload handlers" if i == 0 else f"Read file {i}",
                "status": "completed",
            }), i + 1)
            for i in range(71)
        ])

    summary = "activity/70 tool calls · 1 message"
    run_window(executable, state, [
        {"see": "active-turn/4"}, {"absent": "Scroll to end"},
        {"resize": [640, 640]}, {"see": "thread/Turn navigation"},
        {"key": "cmd-b"}, {"absent": "thread/Turn navigation"},
        {"absent": "turn/5"}, {"max_height": ["turn/1", 10]},
        {"hover": "Show conversations"}, {"absent": "wide-turn/4"},
        {"hover": "turn/1"}, {"see": "wide-turn/1"}, {"absent": "wide-turn/4"},
        {"see": "turn-question/How should we handle upload 1?"},
        {"contains": "turn-response/Response 1 Start with the upload handler."},
        {"click": "turn/1"}, {"in_upper_half": "You/How should we handle upload 1?"}, {"see": "active-turn/1"},
        {"see": summary}, {"absent": "Earlier activity omitted"},
        {"click": summary}, {"see": "Earlier activity omitted"}, {"click": summary},
        {"hover": "Show conversations"}, {"absent": "wide-turn/1"},
        {"click": "turn/3"}, {"in_upper_half": "You/How should we handle upload 3?"}, {"see": "active-turn/3"},
        {"center_x": ["Scroll to end", 320]}, {"key": "cmd-shift-j"},
        {"see": "active-turn/4"}, {"absent": "Scroll to end"},
        {"key": "cmd-b"}, {"see": "thread/Turn navigation"},
        {"click": "Hide conversations"}, {"see": "turn/3"},
    ], env)


def check_virtual_sidebar(executable, checkout, env):
    state = checkout / "virtual-sidebar-state"
    name = "Sidebar fixture"
    run_window(executable, state, launch_thread(checkout, name, current=True), env)
    with sqlite3.connect(state / "huggler.sqlite3") as db:
        db.executemany("""
            INSERT INTO thread(id,project,name,provider,provider_instance,worktree_path)
            SELECT ?,project,?,provider,provider_instance,worktree_path FROM thread WHERE name=?
        """, [(f"sidebar-{i}", f"Conversation {i:03d}", name) for i in range(120)])

    header = "section/Ready/121"
    last = "thread/Conversation 000"
    run_window(executable, state, [
        {"resize": [1100, 760]}, {"see": header}, {"absent": last},
        {"click": header}, {"see": "section/Archived/0"},
        {"click": header}, {"absent": last},
        # Focus the viewport through the gap between the header and first row.
        {"click_from_bottom_right": [header, [40, -2]]},
        {"key": "end"}, {"see": last}, {"see": "section/Archived/0"},
        {"key": "home"}, {"see": header}, {"absent": last},
    ], env)


def check_stash(executable, checkout, env):
    state = checkout / "stash-state"
    title = "Set aside for later"
    active = "Keep working"
    run_window(executable, state, [
        *launch_thread(checkout, title),
        *launch_thread(checkout, active),
        {"resize": [640, 440]}, {"hover": "thread/" + title},
        {"click": "Stash/" + title}, {"in_lower_half": "section/Stash/1"},
        {"absent": "thread/" + title}, {"see": "Ready/" + active + "/New conversation"},
    ], env)
    run_window(executable, state, [
        {"see": "section/Stash/1"}, {"absent": "thread/" + title},
        {"click": "section/Stash/1"}, {"see": "Stash/" + title + "/Stashed"},
        {"click": "thread/" + title}, {"see": "status/Ready"},
        {"hover": "thread/" + title}, {"click": "Unstash/" + title},
        {"see": "Ready/" + title + "/New conversation"}, {"absent": "section/Stash/1"},
    ], env)
    (state / "preferences.json").write_text(json.dumps({"followUp": "steer"}))
    run_window(executable, state, [
        {"see": "Ready/" + title + "/New conversation"}, {"absent": "section/Stash/1"},
        {"hover": "thread/" + title}, {"click": "Stash/" + title},
        {"see": "Stash/" + title + "/Stashed"},
        {"click": "Message"}, {"type": "draft"}, {"see": "Stash/" + title + "/Stashed"},
        {"key": "cmd-a"}, {"type": "stash while running"}, {"key": "enter"},
        {"see": "Working/" + title + "/Running"},
        {"absent": "section/Stash/1"},
        {"hover": "thread/" + title}, {"click": "Stash/" + title},
        {"see": "Stash/" + title + "/Stashed"},
        {"click": "Message"}, {"type": "request input"}, {"click": "Send follow-up"},
        {"see": "Needs attention/" + title + "/Answer requested"},
        {"absent": "section/Stash/1"}, {"click": "Dismiss questions"},
        {"see": "Codex/reply stash while running"},
        {"see": "Ready/" + title + "/Completed"}, {"absent": "section/Stash/1"},
    ], dict(env, HUGGLER_CODEX=str(ROOT / "tests/fixtures/context-provider.py")))
    run_window(executable, state, [
        {"see": "Ready/" + title + "/Completed"}, {"absent": "section/Stash/1"},
    ], env)


def check_side_chat(executable, checkout, env):
    state = checkout / "side-chat-state"
    (checkout / "side-notes.txt").touch()
    env = dict(env, HUGGLER_CODEX=str(ROOT / "tests/fixtures/context-provider.py"))
    run_window(executable, state, [
        {"resize": [1120, 740]}, *launch_thread(checkout, "Side chat history"),
        {"see": "Hide overview"}, {"absent": "New side chat"},
        *send_message("/btw"), {"see": "Side chat message"},
        {"above": ["Overview tab", "Switch side chat"]},
        {"in_lower_half": "Switch side chat"},
        {"click": "Close side chat"}, {"absent": "Side chat message"},
    ], env)
    run_window(executable, state, [
        {"resize": [1120, 740]}, {"see": "New side chat"},
        {"absent": "Side chat message"}, {"resize": [640, 440]},
        {"click": "Traces tab"}, *send_message("/side"),
        {"click": "Side chat message"}, {"type": "Line one"}, {"key": "shift-enter"},
        {"type": "Line two"}, {"key": "shift-enter"}, {"type": "Line three"},
        {"above": ["Send side message", "Hide bottom panel"]},
        {"above": ["Overview tab", "Switch side chat"]},
        {"click": "Side chat message"}, {"key": "cmd-a"}, {"type": "Review @side-notes"},
        {"see": "suggestion/side-notes.txt"}, {"key": "enter"}, {"see": "Remove @side-notes.txt"},
        {"type": "with /build"}, {"see": "suggestion//build-guide"}, {"key": "enter"},
        {"see": "Remove /build-guide"}, {"click": "Send side message"},
        {"see": "Mention/@side-notes.txt"}, {"see": "Mention//build-guide"},
    ], env)


def main():
    executable = Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory() as tmp:
        checkout = Path(tmp)
        subprocess.run(["git", "init", "-q", tmp], check=True)
        check_streaming_scroll(executable, checkout, os.environ)
        check_stash(executable, checkout, os.environ)
        check_virtual_sidebar(executable, checkout, os.environ)
        check_turn_rail(executable, checkout, os.environ)
        check_side_chat(executable, checkout, os.environ)
        state = checkout / "state"
        run_window(executable, state, launch_thread(checkout, "Long history"), os.environ)
        long_message = "a" * 8192 + " a unique ending"
        with sqlite3.connect(state / "huggler.sqlite3") as db:
            thread, = db.execute("SELECT id FROM thread").fetchone()
            for i in range(1000):
                db.execute("INSERT INTO run(id,thread_id,status,ordinal) VALUES(?,?,'completed',?)",
                           (str(i), thread, i + 1))
                db.execute("INSERT INTO message(id,run_id,role,text) VALUES(?,?,'assistant',?)",
                           (str(i), str(i), long_message if i == 998 else f"Answer {i}"))
            db.execute("UPDATE run SET status='failed', error=?, ordinal=1002 WHERE id='999'",
                       ("Provider could not finish this turn.",))
            db.execute("INSERT INTO run(id,thread_id,status,ordinal) VALUES('canceled',?,'interrupted',1001)",
                       (thread,))
            db.execute("INSERT INTO message(id,run_id,role,text) VALUES('canceled','canceled','user',?)",
                       ("Canceled before delivery",))
        error_response = "error/Provider could not finish this turn."
        steps = [
            {"see": error_response},
            {"see": "Codex/Answer 999"}, {"absent": "You/Canceled before delivery"},
            {"see": "Codex/Answer 968"}, {"absent": "Codex/Answer 967"}, {"see": "active-turn/32"},
            {"click": "Older"}, {"see": "Codex/Answer 967"}, {"absent": "Codex/Answer 999"},
            {"absent": error_response},
            {"see": "active-turn/1"}, {"see": "Newest"}, {"click": "Scroll to end"},
            {"see": "Codex/Answer 999"}, {"see": error_response},
            {"see": "active-turn/32"}, {"absent": "Scroll to end"},
            {"absent": "Search messages"}, {"click": "expand/998"}, {"see": "Codex/" + long_message},
        ]
        run_window(executable, state, steps, os.environ)
        run_window(executable, state, [
            {"resize": [640, 440]},
            {"center_x": ["Resize conversations", 226]}, {"click": "Create"},
            {"see": "First message"}, {"click": "thread/Long history"}, {"see": "active-turn/32"},
        ], os.environ)
        env = dict(os.environ, HUGGLER_CODEX=str(ROOT / "tests/fixtures/context-provider.py"),
                   HUGGLER_PROMPT_SUGGESTIONS="1")
        starter_state = checkout / "starter-state"
        first = "Explain this project"
        run_window(executable, starter_state, [
            {"resize": [640, 440]}, {"key": "cmd-shift-n"},
            {"click": "Git checkout"}, {"type": str(checkout)}, {"click": "Back to message"},
            {"click": "Choose project"}, {"click": "Start without a project"}, {"click": "model-automatic"},
            {"see": "provider/Codex"}, {"key": "cmd-l"}, {"absent": "provider/Codex"},
            {"click": "model-automatic"}, {"see": "provider/Codex"},
            {"click": "Hide conversations"}, {"absent": "provider/Codex"},
            {"key": "cmd-l"}, {"type": first}, {"click": "Show conversations"},
            {"click": "Send first message"}, {"see": "thread/" + first},
            {"see": "Codex/reply " + first},
        ], env)
        with sqlite3.connect(starter_state / "huggler.sqlite3") as db:
            assert db.execute("SELECT text FROM message WHERE role='user'").fetchall() == [(first,)]
            root, = db.execute("SELECT root FROM project").fetchone()
            assert Path(root).parent == (starter_state / "scratch").resolve()
        run_window(executable, starter_state, [
            {"key": "cmd-n"}, {"key": "cmd-shift-n"}, {"click": "Git checkout"},
            {"key": "cmd-l"}, {"type": str(checkout / "missing")}, {"click": "Back to message"},
            {"click": "First message"}, {"type": "Review my changes"}, {"key": "shift-enter"},
            {"type": "Include the tests."}, {"key": "enter"}, {"contains": "Could not open"},
            {"key": "cmd-shift-n"}, {"click": "Git checkout"}, {"key": "cmd-a"},
            {"type": str(checkout)}, {"click": "Back to message"}, {"click": "Send first message"},
            {"see": "thread/Review my changes"}, {"see": "Ready/Review my changes/Completed"},
        ], env)
        with sqlite3.connect(starter_state / "huggler.sqlite3") as db:
            assert db.execute("SELECT text FROM message WHERE role='user' ORDER BY rowid").fetchall() == [
                (first,), ("Review my changes\nInclude the tests.",),
            ]
        run_window(executable, starter_state, [
            {"resize": [640, 440]},
            {"hover": "thread/" + first}, {"click": "Archive/" + first},
            {"in_lower_half": "section/Archived/1"}, {"absent": "thread/" + first},
            {"hover": "thread/Review my changes"}, {"click": "Archive/Review my changes"},
            {"absent": "section/Ready/1"}, {"in_lower_half": "section/Archived/2"},
            {"absent": "thread/Review my changes"},
            {"click": "section/Archived/2"}, {"see": "Archived conversations"},
            {"see": "thread/" + first}, {"see": "thread/Review my changes"},
            {"hover": "thread/Review my changes"}, {"click": "Reopen/Review my changes"},
            {"see": "section/Archived/1"}, {"see": "Archived conversations"},
            {"click": "thread/" + first}, {"absent": "Archived conversations"},
            {"see": "Codex/reply " + first}, *send_message("Continue"),
            {"see": "Codex/reply Continue"}, {"see": "Ready/" + first + "/Completed"},
            {"click": "section/Archived/0"}, {"see": "Archived conversations"},
            {"see": "No archived conversations"},
        ], env)
        attachment = checkout / "notes.txt"
        attachment.write_text("attachment fixture")
        other = checkout / "other" / "notes.txt"
        other.parent.mkdir()
        other.write_text("second file")
        attachment_state = checkout / "attachment-state"
        select_file = [{"next_file_selection": [str(attachment)]}, {"click": "Attach files"}]
        copy_field = [{"key": "cmd-a"}, {"key": "cmd-c"}, {"key": "right"}]
        first_marker = "⟦Attachment 1: notes.txt⟧"
        second_marker = "⟦Attachment 2: notes.txt⟧"
        run_window(executable, attachment_state, [
            {"key": "cmd-shift-n"}, *select_file, {"see": "Remove notes.txt"},
            {"click": "Back to message"}, {"see": "Remove notes.txt"},
            *copy_field, {"clipboard_text": first_marker},
            {"key": "shift-left"}, {"clipboard_write": "sentinel"}, {"key": "cmd-x"},
            {"clipboard_text": first_marker}, {"key": "cmd-v"},
            {"key": "left"}, {"type": "Before "}, {"key": "right"},
            {"key": "shift-left"}, {"type": "Removed"},
            *copy_field, {"clipboard_text": "Before Removed"},
            {"key": "cmd-a"}, {"key": "backspace"},
            *select_file, *copy_field, {"clipboard_text": second_marker},
            {"click": "Send first message"}, {"see": "Ready/notes.txt/Completed"},
            *select_file, *copy_field, {"clipboard_text": first_marker}, {"click": "Create"},
            {"click": "thread/notes.txt"}, {"click": "Message"}, *copy_field,
            {"clipboard_text": first_marker},
            {"next_file_selection": [str(other)]}, {"click": "Attach files"}, *copy_field,
            {"clipboard_text": first_marker + second_marker},
            {"key": "cmd-left"}, {"type": "Review "}, {"click": "Send"},
            {"see": "Ready/notes.txt/Completed"},
        ], env)
        with sqlite3.connect(attachment_state / "huggler.sqlite3") as db:
            messages = db.execute("SELECT id,attachment_caption FROM message WHERE role='user' ORDER BY rowid").fetchall()
            assert [caption for _, caption in messages] == [
                first_marker, "Review " + first_marker + second_marker,
            ]
            prompts = [text for text, in db.execute("SELECT text FROM message WHERE role='user' ORDER BY rowid")]
            assert 'Text attachment "notes.txt"\nattachment fixture' in prompts[0]
            assert 'Text attachment "notes.txt"\nattachment fixture' in prompts[1]
            assert 'Text attachment "notes.txt"\nsecond file' in prompts[1]
            assert db.execute("SELECT count(*) FROM message_attachment").fetchone() == (3,)
        attachment.unlink()
        other.unlink()
        first_file = f"attachment/{messages[0][0]}/0/notes.txt"
        first_note = f"attachment/{messages[1][0]}/0/notes.txt"
        second_note = f"attachment/{messages[1][0]}/1/notes.txt"
        plain = 'Text attachment "ordinary.txt"'
        run_window(executable, attachment_state, [
            {"resize": [1080, 640]},
            {"see": first_file}, {"see": "You/Review "}, {"absent": "You/"},
            {"right_of": [first_note, "You/Review "]},
            {"same_line": [first_note, "You/Review "]},
            {"same_line": [second_note, "You/Review "]},
            {"absent": "file preview/attachment fixture"}, {"click": first_file},
            {"see": "file preview/attachment fixture"}, {"click": first_file},
            {"absent": "file preview/attachment fixture"},
            {"remember_x": second_note}, {"click": second_note}, {"see": "file preview/second file"},
            {"same_x": second_note},
            {"click": first_note}, {"see": "file preview/attachment fixture"},
            {"absent": "file preview/second file"}, *send_message(plain), {"see": "You/" + plain},
        ], env)

        mixed_state = checkout / "mixed-attachment-state"
        fixtures = ROOT / "tests/fixtures/attachments"
        image = checkout / "diagram.png"
        pdf = checkout / "report.pdf"
        image.write_bytes((fixtures / image.name).read_bytes())
        pdf.write_bytes((fixtures / pdf.name).read_bytes())
        binary = checkout / "payload.bin"
        binary.write_bytes(b"\x00\xff")
        caption = "Request 🖼️\n\n" + "Ｗ" * 48 + "\nBefore "
        tail = " after"
        markers = "⟦Attachment 1: diagram.png⟧ ⟦Attachment 2: report.pdf⟧ ⟦Attachment 3: payload.bin⟧"
        run_window(executable, mixed_state, [
            {"click": "First message"}, {"type": caption + tail},
            *[{"key": "left"} for _ in tail],
            {"next_file_selection": [str(image), str(pdf), str(binary)]},
            {"click": "Attach files"}, {"see": "Remove diagram.png"}, {"see": "Remove report.pdf"},
            {"click": "Remove payload.bin"}, {"absent": "Remove payload.bin"},
            {"key": "cmd-z"}, {"see": "Remove payload.bin"}, *copy_field, {"clipboard_text": caption + markers + tail}, {"click": "Send first message"},
            {"see": "Ready/Request 🖼️/Completed"},
        ], env)
        pasted = "⟦Attachment 1: Pasted image.png⟧"
        run_window(executable, mixed_state, [
            {"resize": [1080, 640]}, {"click": "Message"}, {"type": "Look 😀" + tail},
            *[{"key": "left"} for _ in tail],
            {"clipboard_image": str(image)}, {"key": "cmd-v"},
            *copy_field, {"clipboard_text": "Look 😀" + pasted + tail},
            {"click": "Send"}, {"see": "Ready/Request 🖼️/Completed"}, {"see": "You/Look 😀"},
        ], env)
        image.unlink()
        pdf.unlink()
        binary.unlink()
        with sqlite3.connect(mixed_state / "huggler.sqlite3") as db:
            (message, first_caption), (followup, followup_caption) = db.execute(
                "SELECT id, attachment_caption FROM message WHERE role='user' ORDER BY rowid"
            ).fetchall()
            root, = db.execute("SELECT root FROM project").fetchone()
        assert first_caption == caption + markers + tail
        assert followup_caption == "Look 😀" + pasted + tail
        turns = [
            frame["params"]["input"]
            for line in (Path(root) / "frames.ndjson").read_text().splitlines()
            if (frame := json.loads(line)).get("method") == "turn/start"
        ]
        for inputs, expected in zip(turns, (first_caption, followup_caption), strict=True):
            assert expected in inputs[0]["text"]
            assert [part["type"] for part in inputs] == ["text", "localImage"]
        prefix = f"attachment/{message}"
        pasted_chip = f"attachment/{followup}/0/Pasted image.png"
        saved_pdf = checkout / "saved.pdf"
        saved_pdf.write_bytes(b"replace me")
        pdf_bytes = (fixtures / "report.pdf").read_bytes()
        saved_binary = checkout / "saved.bin"
        run_window(executable, mixed_state, [
            {"resize": [1080, 640]},
            {"same_line": [pasted_chip, "You/Look 😀"]},
            {"right_of": [pasted_chip, "You/Look 😀"]},
            {"right_of": ["You/ after", pasted_chip]},
            {"click": pasted_chip}, {"see": "image preview/Pasted image.png"},
            {"above": [pasted_chip, "image preview/Pasted image.png"]},
            {"above": ["image preview/Pasted image.png", "You/ after"]},
            {"click": pasted_chip},
            {"resize": [640, 640]},
            {"click": prefix + "/0/diagram.png"}, {"see": "image preview/diagram.png"},
            {"see": "Save diagram.png"}, {"click": prefix + "/0/diagram.png"},
            {"click": prefix + "/1/report.pdf"}, {"see": "pdf preview/report.pdf"},
            {"next_save_path": str(saved_pdf)}, {"click": "Save report.pdf"},
            {"file_size": [str(saved_pdf), len(pdf_bytes)]}, {"click": prefix + "/1/report.pdf"},
            {"click": prefix + "/2/payload.bin"}, {"next_save_path": str(saved_binary)},
            {"click": "Save payload.bin"}, {"file_size": [str(saved_binary), 2]},
        ], env)
        assert saved_pdf.read_bytes() == pdf_bytes
        assert saved_binary.read_bytes() == b"\x00\xff"

        suggestion_state = checkout / "suggestion-state"
        toggle_suggestions = [
            {"key": "cmd-,"}, {"click": "General"}, {"click": "Suggest follow-up actions"},
            {"click": "Back to Settings"}, {"click": "Back to workspace"},
        ]
        run_window(executable, suggestion_state, [
            *launch_thread(checkout, "Follow-up"), *send_message("First question"),
            {"see": "writing/reply First question"}, {"absent": "Explain result"},
            {"resize": [640, 440]}, {"see": "Codex/reply First question"},
            {"see": "Explain result"}, {"see": "Review changes"}, {"see": "Run tests"},
            {"same_line": ["Review changes", "Explain result"]}, {"right_of": ["Review changes", "Explain result"]},
            {"same_line": ["Run tests", "Review changes"]}, {"right_of": ["Run tests", "Review changes"]},
            {"above": ["Explain result", "Message"]},
            *toggle_suggestions, {"see": "Codex/reply First question"}, {"absent": "Explain result"},
            *toggle_suggestions, {"see": "Explain result"},
            {"click": "Explain result"}, {"see": "You/Explain the result and point out how to verify it."},
            {"see": "Explain result"}, {"click": "Message"}, {"type": "My own question"},
            {"click": "Explain result"}, {"key": "tab"},
            {"click": "Show overview"}, {"see": "Overview tab"}, {"see": "Resize overview"}, {"key": "cmd-l"},
            {"absent": "Changes tab"}, {"key": "cmd-right"},
            {"type": " about the tests"}, {"click": "Send"}, {"see": "You/My own question about the tests"},
            *send_message("No follow-ups"), {"see": "Codex/reply No follow-ups"}, {"absent": "Explain result"},
            *toggle_suggestions,
            *send_message("Suggestions disabled"), {"see": "Codex/reply Suggestions disabled"},
        ], env)
        assert json.loads((suggestion_state / "preferences.json").read_text())["promptSuggestions"] is False
        run_window(executable, suggestion_state, [
            *send_message("Still disabled"), {"see": "Codex/reply Still disabled"},
        ], env)
        with sqlite3.connect(suggestion_state / "huggler.sqlite3") as db:
            answer, = db.execute(
                "SELECT text FROM message WHERE role = 'assistant' AND text LIKE 'reply First question%'"
            ).fetchone()
            assert answer.startswith("reply First question\n\n<follow_ups>")
            assert "Run the tests &amp; summarize failures." in answer
        frames = [json.loads(line) for line in (checkout / "frames.ndjson").read_text().splitlines()]
        assert all(frame.get("method") != "thread/sample" for frame in frames)
        resumes = [frame["params"]["developerInstructions"] for frame in frames
                   if frame.get("method") == "thread/resume"]
        assert len(resumes) >= 2
        assert all("You are working in Bear" in text and "<follow_ups>" not in text
                   for text in resumes[-2:])
        fixture = str(ROOT / "tests/fixtures/context-provider.py")
        claude_env = dict(env, HUGGLER_CLAUDE_ACP=fixture, CLAUDE_CODE_EXECUTABLE=fixture)
        run_window(executable, checkout / "claude-suggestion-state", [
            *launch_thread(checkout, "Claude follow-up", provider="Claude Agent"),
            *send_message("First Claude question"),
            {"click": "Explain result"},
            {"see": "You/Explain the Claude result in detail."},
        ], claude_env)
    print("Native turn navigation, history paging, full message and suggested replies passed")


if __name__ == "__main__":
    main()
