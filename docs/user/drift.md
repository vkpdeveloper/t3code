# Drift

Drift is Computer Use you talk to. Press a shortcut anywhere on your Mac and just talk: "go to Chrome and open my calendar", "open Gmail and write an email to Priya", "say hi", or "write hi this big". Drift keeps listening and does each thing in your apps, or shows it on your screen. It never talks back.

Drift is in the desktop app on macOS. It is off until you turn it on.

## Turn it on

1. Open **Settings → Drift** and turn on **Drift**.
2. If **Computer Use** isn't ready, choose **Set up**. Drift acts only through [Computer Use](./browser-and-computer-use.md#computer-use), but it doesn't need Computer Use turned on for your threads.
3. Allow the **Microphone**.

## Talk to it

- Press **Control+Space**, or the shortcut you chose in **Settings → Drift**. A pill at the top of your screen shows **Listening**, and the ring around the T3 Code mark follows your voice.
- Say what to do. Drift starts as soon as you pause, and keeps listening while it works. Say more to add to or correct the request, and it changes course.
- Say "stop", "cancel" or "never mind" to stop what it's doing. Drift stays on.
- Press the shortcut again, or the pill's stop button, to turn Drift off. It hears nothing while it's off.

Drift turns your words into text with your **Settings → Voice** choice, like [dictation](./voice-input.md), with your custom words and filler-word removal. With OpenAI, Drift sends your voice in pieces as you speak, so the text is usually ready within a second after you stop. Transcript cleanup with a model is skipped, since it would slow each request.

If you're signed in to OpenRouter, Drift also checks each thing you say with a small, fast model: it stops when you ask it to, and it ignores speech that wasn't for it, such as talking to someone in the room.

## On your screen

Ask Drift to say, show or write something and it appears over every app: "say hi" or "write hello in the top left corner". Text starts small and goes where it covers the least of what you're working on, unless you say where. Say "bigger", "make it 20% larger" or "as big as possible" to grow it. Ask where something is, such as "where's the compose button", and Drift circles it. Clicks go through to the app underneath. It goes away after a few seconds, or when you say "stop" or turn Drift off.

To place text around your windows, Drift takes a small picture of your screen when T3 Code is allowed to record it (System Settings → Privacy & Security → Screen & System Audio Recording). The picture stays on your Mac. Without that permission, Drift keeps text away from your pointer and the front window.

## Where its work goes

Drift creates no threads. **Settings → Drift** lists the last few things you said under **Recent**, with what Drift did. Every request uses the model, effort and speed chosen in **Settings → Drift**, or your default model until you choose one. Drift runs with full access and doesn't stop to ask, and it uses Computer Use for everything, websites in your browser included. Pi and Muse Code can't run Drift, since they don't get Computer Use.

While Drift is on, closing the T3 Code window only hides it, so the shortcut keeps working. Quit T3 Code to stop Drift.
