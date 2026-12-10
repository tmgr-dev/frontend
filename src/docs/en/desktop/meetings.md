---
title: Meeting recorder and transcripts
section: Desktop app
order: 32
description: Record calls on your Mac with microphone and system audio, transcribe them on-device, extract local AI insights, or import a transcript and turn action items into tasks with timecodes.
---

TMGR Desktop can record calls on your Mac, transcribe them locally and turn a transcript into tasks with timecodes. Audio and transcripts stay on your computer.

## Record a meeting {#record}

Open **Meeting transcripts** and turn on **Meeting recorder (beta)**.

Before your first recording:

- **Speech model**: install a local Whisper model in **Manager → Voice** (`large-v3-turbo` is recommended). Without a model, the recorder shows a warning and cannot transcribe.
- **System audio**: capturing the other side of the call requires macOS 14.2 or newer and permission in **System Settings → Privacy & Security → Audio Recording** for TMGR. On older macOS versions only your microphone is recorded.
- **Headphones**: use headphones so the call audio does not echo back into your microphone.
- **Self-test**: click **Run self-test**, speak and play any sound for 3 seconds, and confirm both **Microphone** and **System audio** report **OK**.

Check **I told the participants** (you can copy the built-in disclosure notice with **Copy notice**), add an optional meeting title, and press **Record**.

While recording:

- Live meters show **You** (microphone) and **Others** (system audio). If system audio stays silent, check the macOS Audio Recording permission.
- **Mute** mutes only the TMGR recording, not your call app.
- **Quick note** stamps a short note at the current moment in the recording.

Press **Stop** when the call ends. TMGR transcribes the recording locally on your Mac.

## Local insights and export {#insights}

Under **Recordings**, open a finished recording with **View**:

- **Transcript**: read or copy the timestamped transcript, or export it with **Export .md** or **Export .txt**.
- **Insights**: click **Process locally** to generate a **Summary**, **Decisions**, **Action items**, **Open questions** and grouped **Notes** using your local AI model (set up in **Manager → Voice**). If you edit notes later, **Process again** refreshes the insights.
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
| "Install a speech model in Manager > Voice" | Download a local Whisper model (`large-v3-turbo` recommended) in **Manager → Voice**. |
| "No system audio yet" or **System audio: Silent** | Allow TMGR in **System Settings → Privacy & Security → Audio Recording**, then run **Run self-test** again. |
| "System audio needs macOS 14.2 or newer" | On macOS older than 14.2 only your microphone is captured. |
| "No local model is set up" under Insights | Configure a local model in **Manager → Voice**, or use **Add tasks by hand** after sending to Meeting transcripts. |
| "No timecodes found" on import | Tasks can still be created; they are saved without a timecode reference. |
