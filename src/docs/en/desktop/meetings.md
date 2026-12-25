---
title: Meeting recorder and transcripts
section: Desktop app
order: 32
description: Record calls on your Mac with a floating Manul HUD, live captions, pre-meeting brief, on-device GigaAM v4 or Whisper transcription, call auto-detection, promise detection, and post-meeting autopilot.
---

TMGR Desktop can record calls on your Mac, transcribe them locally, extract promises and action items, and send outcomes to Pages, Tasks, Decisions, or Manager Chat. Audio and transcripts stay on your computer (unless you explicitly choose **External STT**).

## Prepare before the call {#pre-meeting-brief}

Before pressing **Record**, expand **Pre-Meeting Brief** at the top of the recorder:

- Enter a topic, project, or person name and click **Prepare brief**.
- TMGR pulls relevant context from your **Open tasks**, **Past pages**, and **Promises & waiting** (Decisions, promises, and waiting items).
- Click **Copy brief** or **Send to Manager Chat** to share the context with an active session, or click **Start recording** once participants are informed.

## Record a meeting {#record}

Open **Meeting transcripts** and turn on **Meeting recorder (beta)**.

Before your first recording:

- **Speech model**: install **GigaAM v4** (fast RU+EN with punctuation) or a local **Whisper** model (`large-v3-turbo` recommended) in **Manager → Voice**, or pick **External STT** in the **Speech model** selector. Without a model, the recorder shows a warning and cannot transcribe.
- **System audio**: capturing the other side of the call requires macOS 14.2 or newer and permission in **System Settings → Privacy & Security → Audio Recording** for TMGR. On older macOS versions only your microphone is recorded.
- **Headphones**: use headphones so the call audio does not echo back into your microphone.
- **Self-test**: click **Run self-test**, speak and play any sound for 3 seconds, and confirm both **Microphone** and **System audio** report **OK**.
- **Auto-detect calls (macOS)**: turn on **Auto-detect calls** to get a prompt (*"Call detected ({app}) — start recording?"*) when a call app becomes active. You can click **Start recording** or **Dismiss** (snoozes for 30 minutes).

Check **I told the participants** (you can copy the built-in disclosure notice with **Copy notice**), add an optional meeting title, and press **Record** — or start and stop from any app with the global hotkey **Control+Shift+M** (enable and customize it in **Manager → Voice → Global Meeting Recorder**, with automatic collision checks against Dictation and Voice Inbox hotkeys).

While recording, the floating **Manul Meeting HUD** appears in two states:

- **Collapsed pill**: compact always-on-top indicator with elapsed time, live meters (**You** and **Others**), **Mute** (mutes only the TMGR recording, not your call app), **Stop**, and **Expand**.
- **Expanded HUD** with two tabs:
  - **Captions & Notes**: toggle **Live captions** (`Live ON` / `Live OFF`), drop a 1-click **Mark moment** bookmark, or tag timestamped notes with **Task**, **Decision**, **Explain**, or **Deep dive** chips.
  - **Ask Chat**: pick an open Manager Chat session and ask a question about the live meeting. TMGR tracks a per-session delta watermark so follow-ups send only the new transcript segment (or switch to **Full meeting**).

Press **Stop** (or press **Control+Shift+M** again) when the call ends. TMGR transcribes the recording using the selected speech model.

## Local insights, promises and autopilot {#insights}

Under **Recordings**, open a finished recording with **View**:

- **Transcript**: read or copy the timestamped transcript, export with **Export .md** or **Export .txt**, or switch the **Speech model** (`GigaAM v4`, installed `Whisper`, or `External STT`) and click **Re-transcribe** while the audio file is still saved.
- **Insights**: click **Process locally** to generate a **Summary**, **Decisions**, **Action items**, **Open questions**, **Promises**, and grouped **Notes** using your local AI model (set up in **Manager → Voice**). If you edit notes later, **Process again** refreshes the insights.
- **Promise detector**: automatically separates commitments into **You promised** (click **+ Promise** to track) and **Promised to you** (click **+ Waiting** to track), with detected due times.
- **Post-Meeting Autopilot**: act on insights directly from the recording card without leaving TMGR:
  - **Save to Page** / **Update Page**: pick a **Workspace** and **Parent page** (or **Root (top level)**) to explicitly create or update a meeting page.
  - **+ Task** / **+ Promise**: approval-gated 1-click creation from extracted action items and commitments.
  - **→ Decisions**: send a single-card **Meeting digest** (with choices such as *Apply all (Tasks + Page)* or *Save Page only*) or **Open questions** card to the Decisions inbox. Enable **Auto-send digest to Decisions after processing** to send the digest automatically after local processing.
  - **Discuss with agent**: pick an active **Manager Chat session** and send the meeting insights straight to an agent.
- **Send to Meeting transcripts** (or **Send action items to Meeting transcripts**): sends the transcript into the task-creation flow.
- **Delete audio** removes the audio file while keeping the transcript; **Delete** removes both from this computer.

## Import a transcript {#import}

You can also bring in a transcript from any other tool. Click **Import transcript**:

1. Set a **Meeting title** and **Date**.
2. Choose a `.txt`, `.md`, `.srt` or `.vtt` file, or paste the text directly (up to 1,000,000 characters). Timecodes like `[12:34]`, `1:02:03` and subtitle cues are detected automatically.
3. Confirm **I told the participants this call was recorded and transcribed**.
4. Click **Find action items** to extract candidates with your local AI server (nothing is sent to TMGR servers; if your AI server is on another machine on your LAN, TMGR asks before sending), or click **Add tasks by hand** to pick lines yourself.

## Review and create tasks {#review}

On the **Review action items** step:

- Edit each suggested task title, review its **Quote** and **Why**, or add more items directly from the transcript with **Add from transcript**. Suggestions whose quote cannot be matched in the transcript are dropped automatically.
- Optionally check **Also save the transcript as a page** to create a Meeting page alongside the tasks.
- Click **Create tasks**. Tasks, comments and the optional Meeting page are saved in the active workspace (cloud or local).

Imported transcripts stay on this computer for 30 days and are then deleted automatically; tasks you already created remain in your workspace.

## Troubleshooting {#troubleshooting}

| What you see | What to do |
| --- | --- |
| "Install a speech model in Manager > Voice" | Download **GigaAM v4** or a local **Whisper** model (`large-v3-turbo` recommended) in **Manager → Voice**, or choose **External STT**. |
| "No system audio yet" or **System audio: Silent** | Allow TMGR in **System Settings → Privacy & Security → Audio Recording**, then run **Run self-test** again. |
| "System audio needs macOS 14.2 or newer" | On macOS older than 14.2 only your microphone is captured. |
| "No local model is set up" under Insights | Configure a local model in **Manager → Voice**, or use **Add tasks by hand** after sending to Meeting transcripts. |
| "No timecodes found" on import | Tasks can still be created; they are saved without a timecode reference. |
