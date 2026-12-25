---
title: Talk to the Manager by voice
section: Desktop app
order: 31
description: Dictate to Manager Chat, use GigaAM v4 or Whisper offline, run hands-free Talk mode, Voice Calls with WebRTC, Voice Briefing, and Walk Mode.
---

[Manager Chat](/docs/desktop/manager-chat) in TMGR Desktop can listen to you and read replies aloud. **Talk** mode dictates messages and runs voice commands. **Voice Call** is a live two-way conversation synced with your chat. **Walk Mode** is a spoken dialog with the Manager that keeps working while the window is in the background. For dictating into any macOS app or creating tasks from anywhere, see [System voice (macOS)](/docs/desktop/manager-chat#system-voice).

## Set up the voice {#setup}

Open the right panel of Manager Chat and choose **Voice**. Four sections matter:

- **Speech-to-text**: the recognition engine. Run offline on this computer with **GigaAM v4** (~236 MB, fast RU+EN + IT terms with punctuation) or **Whisper** (Tiny through `large-v3-turbo`), paired with automatic **DPDFNet** noise suppression (~2.8 MB). Models download on demand (or via the 4-step **Setup guide** in the System voice card). Until a local model is installed, Talk shows "No local Whisper model is installed yet" with **Open Voice settings**. You can use your own OpenAI-compatible transcription server instead; a server outside this computer must be allowed first.
- **Talk mode**: the push-to-talk key, how a message is sent, the confirmation delay and **Barge-in**.
- **Read aloud**: reads agent replies aloud. It uses a voice installed on this computer, or an external voice from a speech server or a program you run.
- **Commands**: your own wake, sleep, send and window focus phrases, separated by commas. Built-in phrases always work.

If the microphone is blocked, a banner says "Microphone access is blocked". Allow the microphone for the app in system settings and press **Check again**. The microphone is chosen under **Microphone input**.

## Dictate a message {#dictate}

- **Push-to-Talk**: hold the key (the hint shows it) and speak. It works from anywhere in the app.
- **Talk** in the chat header, or **Start Hands-Free Talk Mode** in the Voice Control bar: the app keeps listening. The badge shows **Listening**, **Dictation**, **Command**, **Transcribing…**, **Sent**, **Standby** or **Muted**.

Your words go into the message box. Say "send" to send the message, or "cancel". With **Hands-free send** set to **Auto-send 1.8 s**, the message goes after a short countdown that you can cancel. The default is **Confirm by voice**. **Confirmation delay** sets how long voice actions wait before they run.

While you edit by voice: "replace X with Y", "undo last", "clear draft", "new line", "start over".

## Voice commands {#commands}

The **Voice Commands** list in the Voice Control bar shows all of them. Some examples:

- Go to a chat: "open [name]", "next chat", "next unread".
- Say something to a chat directly: "in [name] say [text]".
- Scroll: "scroll down", "scroll to top".
- Read and stop: "read aloud", "stop speaking".
- Sleep and wake: "sleep" or "standby" pauses listening. "TMGR", "wake up" or "resume" brings it back. In standby only wake phrases are heard. **Mute** turns the microphone off completely.
- Agents: "stop agent" asks for a confirmation first. Say "yes" or press **Confirm stop**.
- Reminders: "promised Pete in an hour to send the logs" creates a routine with a 5-minute reminder.

Russian phrases work too, such as "отправь", "отмена" and "открой [имя]". Use **Test command** in Voice settings to type a phrase and see which command it would trigger. Nothing is executed.

**Barge-in** lets you interrupt reading by speaking. It works in Talk mode and is best with headphones.

## Voice Call and Voice Briefing {#voice-call}

- **Voice Call**: press **Call** in Manager Chat for a low-latency (~300 ms) live conversation. Audio connects directly over **WebRTC** using backend-minted ephemeral tokens, with automatic WebSocket fallback if WebRTC is unavailable. Live context stays synced bidirectionally between Manager Chat and the active Voice Call — messages typed in chat are visible during the call, and a recap is posted back to the chat when the call ends.
- **Voice Briefing**: press **Voice Briefing** in the Manager Chat header for a quick morning or evening summary of your open Decisions, today's routines, and unread agent replies. Press **Read aloud** to hear a 60-second TTS summary, or **Voice Call Briefing** to start a voice call pre-loaded with the briefing so you can act hands-free.

## Walk Mode {#walk}

Walk Mode is a hands-free dialog for when you are away from the screen. It keeps listening while the window is in the background, and it exists only while it is on. It is available on macOS.

Start it with **Walk Mode** in the Voice Control bar, from the tray menu, or by saying "walk mode". It needs a working voice for spoken replies and the **Voice LLM** (**Voice** panel, **Voice LLM**), which understands what you ask. If something is missing, the app says what: "Walk Mode needs the voice language model" or "Walk Mode needs a working voice for spoken replies". While it runs, the tray icon has a red dot and the Voice bar shows the **Walk Mode** badge.

Ask in plain words, in English or Russian. Walk Mode can:

- list your chats;
- read a chat, or summarize it: "what is new in [name]";
- send a message to a chat: "write to [name] ...";
- create a routine: "remind me tomorrow at 10 ...".

If it cannot match a phrase, it tells you what it can do.

Sending a message and creating a routine are read back first, for example "Send to [chat]: [text]. Okay?". Answer "yes" to run it exactly as read, or "cancel". You can also correct the text: "change ...". A message sent this way is at most 300 characters. Speech in the background never goes to the chat input or the clipboard.

Walk Mode turns off when:

- you say "stop walk mode";
- it is quiet for a while: 10 minutes by default, 5 to 30 in **Turn off after silence**;
- the computer sleeps or the screen locks;
- the microphone is lost.

It is never restored after a restart. If the tray indicator cannot be shown, Walk Mode does not start. If the chosen microphone is missing, it does not start either.

## Troubleshooting {#troubleshooting}

| What you see | What to do |
| --- | --- |
| "No local Whisper model is installed yet" | Download a model in **Voice**, or set up a transcription server. |
| "Microphone access is blocked" | Allow the microphone for the app in system settings, then **Check again**. |
| A phrase is typed instead of acting | It was not matched as a command. Check it with **Test command**. |
| "Walk Mode needs the voice language model" | Turn on **Voice LLM** in Voice settings. |
| "The selected microphone is unavailable. Walk Mode did not start." | Pick another microphone or the system default. |
